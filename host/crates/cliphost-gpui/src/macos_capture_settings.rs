//! Capture and Quick Save share a RustShot profile. Keep a single editing
//! session across both tabs and never submit a folder as free-form text.
use super::*;
use crate::preview::SettingsTokens;
use gpui::Div;
use rustshot::macos_editor::{self as shot, SaveProfile};
#[path = "macos_record_settings.rs"]
mod recording;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Capture,
    Save,
    Record,
}

#[derive(Clone, Copy)]
enum Action {
    Record(recording::Edit),
    Finish(u8),
    History(bool),
    Jpeg(bool),
    ResetPattern,
    Choose,
    Recent,
    Reload,
    Repair,
    Save,
}

fn quality_range() -> SliderDomain {
    SliderDomain::new(1., 100., 1.).expect("valid JPEG quality interval")
}

pub(super) struct Page {
    tab: Option<Tab>,
    tokens: Option<DesignTokens>,
    dark: bool,
    language: LanguageMode,
    scroll: ScrollHandle,
    pattern: Entity<SearchInput>,
    quality: Option<Entity<SettingsSlider>>,
    subscriptions: Vec<Subscription>,
    base: Option<SaveProfile>,
    draft: Option<SaveProfile>,
    recording: Option<recording::Draft>,
    #[cfg(debug_assertions)]
    record_fixture: rustshot::macos_record::RecordingDefaults,
    busy: bool,
    message: Option<(bool, String)>,
    generation: u64,
    isolated: bool,
    #[cfg(debug_assertions)]
    fixture: Option<SaveProfile>,
    #[cfg(debug_assertions)]
    directory_layout: std::cell::RefCell<Option<gpui::TextLayout>>,
}

impl Page {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let pattern = cx.new(|cx| {
            let mut input = SearchInput::new(window, cx);
            input.set_placeholder("", cx);
            input.set_double_click_clears(false);
            input
        });
        let edits = cx.subscribe_in(&pattern, window, |this, _, event, _, cx| {
            if !this.busy && this.tab == Some(Tab::Save) && matches!(event, SearchEvent::Changed(_)) {
                this.message = None;
                cx.notify();
            }
        });
        // IME start/cancel can change control availability without committing text.
        let composition = cx.observe(&pattern, |_, _, cx| cx.notify());
        let isolated = cliphost_core::is_headless();
        Self {
            tab: None,
            tokens: None,
            dark: false,
            language: displayed_language(),
            scroll: ScrollHandle::new(),
            pattern,
            quality: None,
            subscriptions: vec![edits, composition],
            base: None,
            draft: None,
            recording: None,
            #[cfg(debug_assertions)]
            record_fixture: Default::default(),
            busy: false,
            message: None,
            generation: 0,
            isolated,
            #[cfg(debug_assertions)]
            fixture: isolated.then(shot::fixture_save_profile),
            #[cfg(debug_assertions)]
            directory_layout: Default::default(),
        }
    }

    pub(super) fn can_leave(&self, cx: &App) -> bool {
        !self.busy && !self.editing(cx) && !self.dirty(cx)
    }

    fn editing(&self, cx: &App) -> bool {
        self.pattern.read(cx).is_composing()
            || self.quality.as_ref().is_some_and(|s| s.read(cx).is_interacting())
    }

    fn dirty(&self, cx: &App) -> bool {
        self.recording.as_ref().is_some_and(recording::Draft::dirty) ||
            self.draft != self.base || self.base.as_ref().is_some_and(|base| {
            self.pattern.read(cx).text() != base.pattern
        })
    }

    fn values(&self, cx: &App) -> Option<SaveProfile> {
        let mut draft = self.draft.clone()?;
        let pattern = self.pattern.read(cx).text();
        // A paste can be arbitrarily large. Preserve the editor's full text
        // but let the native validator report the template length limit.
        draft.pattern = if pattern.len() > 1024 { String::new() } else { pattern.to_owned() };
        Some(draft)
    }

    pub(super) fn suspend(&mut self, cx: &mut Context<Self>) {
        if self.can_leave(cx) {
            if let Some(slider) = &self.quality {
                slider.update(cx, |slider, cx| slider.set_enabled(false, cx));
            }
            self.tab = None;
            self.base = None;
            self.draft = None;
            self.recording = None;
            self.message = None;
            self.generation = self.generation.wrapping_add(1);
        }
    }

    pub(super) fn show(
        &mut self,
        id: &str,
        tokens: DesignTokens,
        dark: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = match id {
            "shot-capture" => Tab::Capture,
            "shot-save" => Tab::Save,
            "shot-record" => Tab::Record,
            _ => return,
        };
        let switch = self.tab != Some(tab);
        if switch && !self.can_leave(cx) {
            return;
        }
        let t = tokens.theme(dark);
        let restyle = self.language != displayed_language() || self.dark != dark ||
            self.tokens.as_ref().is_none_or(|old| old.theme(self.dark) != t ||
                old.settings.control_height != tokens.settings.control_height);
        if restyle {
            let p = SettingsPalette::new(t);
            self.pattern.update(cx, |input, cx| {
                input.set_colors(InputColors {
                    background: p.control,
                    foreground: color(&t.text),
                    placeholder: color(&t.text_muted),
                    border: p.control_border,
                    selection: color(&t.tab_active),
                    caret: color(&t.accent),
                }, cx);
                input.set_metrics(tokens.settings.control_height, 13., 8., cx);
            });
            if let Some(quality) = &self.quality {
                quality.update(cx, |slider, cx| slider.set_colors(t, p, cx));
            } else {
                let slider = cx.new(|cx| SettingsSlider::new(quality_range(), 90., t, p, window, cx));
                self.subscriptions.push(cx.subscribe_in(&slider, window, |this, slider, event, window, cx| {
                    if !this.slider_enabled() || this.pattern.read(cx).is_composing()
                        || !slider.read(cx).accepts(event)
                        || !(event.request_focus || slider.read(cx).focus_handle().is_focused(window))
                    {
                        slider.update(cx, |slider, cx| slider.retire(cx));
                        this.sync_quality(cx);
                        return;
                    }
                    if event.request_focus {
                        window.focus(&slider.read(cx).focus_handle());
                    }
                    if let Some(draft) = &mut this.draft {
                        draft.quality = event.value as u8;
                        this.message = None;
                        cx.notify();
                    }
                }));
                // Mouse-up can end the drag without emitting another value.
                self.subscriptions.push(cx.observe(&slider, |_, _, cx| cx.notify()));
                self.quality = Some(slider);
            }
            self.dark = dark;
            self.language = displayed_language();
        }
        self.tokens = Some(tokens);
        if switch {
            self.tab = Some(tab);
            self.scroll = ScrollHandle::new();
            self.reload(window, cx);
        } else if restyle {
            cx.notify();
        }
    }

    fn slider_enabled(&self) -> bool {
        !self.busy && self.tab == Some(Tab::Save) && self.draft.as_ref().is_some_and(|d| d.jpeg)
    }

    fn sync_quality(&self, cx: &mut Context<Self>) {
        if let Some(slider) = &self.quality {
            slider.update(cx, |slider, cx| {
                slider.set_enabled(self.slider_enabled(), cx);
                if let Some(draft) = &self.draft {
                    slider.synchronize(quality_range(), f64::from(draft.quality), cx);
                }
            });
        }
    }

    fn interactive(&self) -> bool {
        !self.isolated && !cliphost_core::is_headless() && crate::macos_capture_feature::enabled()
    }

    fn snapshot(&self) -> Result<SaveProfile, String> {
        #[cfg(debug_assertions)]
        if self.isolated && cliphost_core::is_headless() {
            return self.fixture.clone().ok_or_else(|| "Missing capture fixture".into());
        }
        if !self.interactive() {
            return Err(tr("截图设置不可用。", "Capture settings are unavailable.").into());
        }
        shot::save_profile()
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.generation = self.generation.wrapping_add(1);
        self.message = None;
        self.base = None;
        self.recording = None;
        let loaded = if self.tab == Some(Tab::Record) {
            self.record_snapshot().map(|draft| self.recording = Some(draft))
        } else {
            self.snapshot().map(|profile| self.base = Some(profile))
        };
        if let Err(error) = loaded {
            self.message = Some((true, error));
        }
        self.draft = self.base.clone();
        let pattern = self.base.as_ref().map(|base| base.pattern.clone()).unwrap_or_default();
        self.pattern.update(cx, |input, cx| input.set_text(pattern, window, cx));
        self.sync_quality(cx);
        cx.notify();
    }

    fn set_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        self.busy = busy;
        self.generation = self.generation.wrapping_add(1);
        self.pattern.update(cx, |input, cx| input.set_read_only(busy, cx));
        self.sync_quality(cx);
        cx.notify();
    }

    fn submit(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let Some(base) = self.base.clone() else { return };
        let Some(draft) = self.values(cx) else { return };
        let save = matches!(action, Action::Save);
        if save != self.dirty(cx) || self.busy || self.editing(cx)
            || (!save && self.tab != Some(Tab::Save))
            || (matches!(action, Action::Recent) && (!draft.history || draft.recent.is_none()))
        {
            return;
        }
        if save {
            if let Err(error) = shot::preview_save_name(&draft) {
                self.message = Some((true, error));
                cx.notify();
                return;
            }
        }
        // No fixture action may reach a live picker or native preference store.
        #[cfg(debug_assertions)]
        if self.isolated && cliphost_core::is_headless() {
            if save && self.fixture.as_ref() == Some(&base) {
                self.fixture = Some(draft);
                self.reload(window, cx);
            } else {
                self.message = Some((true, "Fixture conflict".into()));
                cx.notify();
            }
            return;
        }
        if !self.interactive() {
            self.message = Some((true, tr("截图设置不可用。", "Capture settings are unavailable.").into()));
            cx.notify();
            return;
        }
        self.message = None;
        self.set_busy(true, cx);
        let (send, receive) = tokio::sync::oneshot::channel();
        let reply = move |result| { let _ = send.send(result); };
        let started = match action {
            Action::Save => shot::apply_save_profile(&base, &draft, reply),
            Action::Choose => shot::choose_save_folder(reply),
            Action::Recent => shot::use_recent_save_folder(&base, reply),
            _ => unreachable!(),
        };
        if let Err(error) = started {
            self.set_busy(false, cx);
            self.message = Some((true, error));
            return;
        }
        self.await_save(receive, Some(base), window, cx);
    }

    fn await_save(
        &mut self,
        receive: tokio::sync::oneshot::Receiver<Result<(), String>>,
        previous: Option<SaveProfile>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let result = receive.await.unwrap_or_else(|_| {
                Err(tr("保存未完成，请重试。", "The operation did not finish. Try again.").into())
            });
            let _ = this.update_in(cx, |this, window, cx| {
                this.set_busy(false, cx);
                match result {
                    Err(error) => this.message = Some((true, error)),
                    Ok(()) => {
                        this.reload(window, cx);
                        if this.recording.is_some() || (this.base.is_some() && this.base != previous) {
                            this.message = Some((false, tr("已保存", "Saved").into()));
                        }
                    }
                }
            });
        }).detach();
    }

    fn dispatch(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.editing(cx) { return; }
        match action {
            Action::Reload => return self.reload(window, cx),
            _ if self.tab == Some(Tab::Record) => return self.record_action(action, window, cx),
            Action::Repair if self.base.is_none() && self.interactive() => {
                self.message = Some(match crate::macos_workspace::invoke("shot-capture", cx) {
                    Ok(()) => (false, tr("修复后点“重新加载”。", "Reload after repairing the settings.").into()),
                    Err(message) => (true, message.to_owned()),
                });
                cx.notify();
                return;
            }
            Action::Save | Action::Choose | Action::Recent => return self.submit(action, window, cx),
            _ => {}
        }
        let Some(draft) = &mut self.draft else { return };
        match (self.tab, action) {
            (Some(Tab::Capture), Action::Finish(value @ 0..=4)) => draft.finish = value,
            (Some(Tab::Capture), Action::History(value)) => draft.history = value,
            (Some(Tab::Save), Action::Jpeg(value)) => draft.jpeg = value,
            (Some(Tab::Save), Action::ResetPattern) => {
                self.pattern.update(cx, |input, cx| input.set_text(shot::default_save_pattern(), window, cx));
            }
            _ => return,
        }
        self.message = None;
        self.sync_quality(cx);
        cx.notify();
    }
}

#[cfg(debug_assertions)]
impl Page {
    pub(super) fn verify(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        assert!(self.isolated && cliphost_core::is_headless() && self.can_leave(cx));
        let original = self.fixture.clone().expect("isolated capture profile");
        if self.tab == Some(Tab::Save) {
            let shown = self.directory_layout.borrow();
            let layout = shown.as_ref().expect("missing output folder");
            assert_eq!(layout.text(), original.directory);
            println!("GPUI measured the gallery labels and full output path in the mounted workbench.");
        }
        let tab = self.tab.expect("capture settings must be visible");
        let tokens = self.tokens.clone().expect("visible settings need tokens");
        let dark = self.dark;
        self.show("shot-capture", tokens.clone(), dark, window, cx);
        for finish in 0..=4 {
            self.dispatch(Action::Finish(finish), window, cx);
            assert_eq!(self.draft.as_ref().unwrap().finish, finish);
        }
        self.dispatch(Action::History(!original.history), window, cx);
        assert!(!self.can_leave(cx));
        self.show("shot-save", tokens.clone(), dark, window, cx);
        assert!(self.tab == Some(Tab::Capture));
        self.dispatch(Action::Reload, window, cx);
        assert_eq!(self.values(cx).as_ref(), Some(&original));
        self.show("shot-save", tokens.clone(), dark, window, cx);
        let generation = self.generation;
        self.pattern.update(cx, |field, cx| field.set_text("invalid/name".into(), window, cx));
        self.dispatch(Action::Save, window, cx);
        assert!(matches!(self.message, Some((true, _))) && !self.can_leave(cx));
        self.dispatch(Action::ResetPattern, window, cx);
        self.dispatch(Action::Jpeg(true), window, cx);
        self.pattern.update(cx, |field, cx| field.set_text("示例_{width}x{height}".into(), window, cx));
        self.show("shot-save", tokens.clone(), dark, window, cx);
        assert_eq!(self.generation, generation);
        let pending = self.values(cx).unwrap();
        assert!(self.slider_enabled());
        assert_eq!(shot::preview_save_name(&pending).unwrap(), "示例_1920x1080.jpg");
        self.fixture.as_mut().unwrap().quality = 55;
        self.dispatch(Action::Save, window, cx);
        assert_eq!(self.values(cx).as_ref(), Some(&pending));
        assert!(matches!(self.message, Some((true, _))) && !self.can_leave(cx));
        self.dispatch(Action::Reload, window, cx);
        assert_eq!(self.values(cx).unwrap().quality, 55);
        self.dispatch(Action::Jpeg(true), window, cx);
        self.dispatch(Action::Save, window, cx);
        assert!(self.can_leave(cx) && self.base.as_ref().is_some_and(|p| p.jpeg && p.quality == 55));
        self.fixture = Some(original);
        self.reload(window, cx);
        if tab == Tab::Capture {
            self.show("shot-capture", tokens, dark, window, cx);
        }
        assert!(self.can_leave(cx) && self.values(cx) == self.fixture);
        println!("Capture settings checked isolated drafts, filename preview, conflicts and cancellation.");
    }
}

struct Surface<'a> {
    theme: &'a ThemeTokens,
    sizes: &'a SettingsTokens,
    palette: SettingsPalette,
    generation: u64,
    enabled: bool,
    narrow: bool,
}

impl Surface<'_> {
    fn group(&self, title: &'static str, rows: impl IntoIterator<Item = AnyElement>) -> Div {
        widgets::section(title, self.sizes, self.theme)
            .child(widgets::card(rows, self.sizes, self.palette))
    }

    fn label(&self, title: &'static str) -> Div {
        widgets::label(false, self.theme).child(title)
    }

    fn button(
        &self,
        id: impl Into<gpui::ElementId>,
        title: impl Into<SharedString>,
        command: Option<Action>,
        cx: &Context<Page>,
    ) -> gpui::Stateful<Div> {
        let palette = self.palette;
        let generation = self.generation;
        let id = id.into();
        let title = title.into();
        let primary = id == gpui::ElementId::from("shot-apply");
        div().id(id).min_h(px(self.sizes.control_height)).px(px(11.)).flex_none()
            .flex().items_center().justify_center().rounded(px(7.)).border_1()
            .text_size(px(13.)).text_color(color(&self.theme.text))
            .bg(if primary { palette.selected } else { palette.control })
            .border_color(if primary { palette.selected_border } else { palette.control_border })
            .when(!self.enabled || command.is_none(), |button| button.opacity(0.5))
            .when_some(command.filter(|_| self.enabled), |button, action| {
                button.cursor_pointer().hover(move |s| s.bg(palette.control_hover).border_color(palette.focus_border))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.generation == generation {
                            this.dispatch(action, window, cx);
                        }
                    }))
            })
            .child(title)
    }

    fn choice(
        &self,
        id: impl Into<gpui::ElementId>,
        title: impl Into<SharedString>,
        active: bool,
        action: Action,
        cx: &Context<Page>,
    ) -> gpui::Stateful<Div> {
        let palette = self.palette;
        self.button(id, title, Some(action), cx)
            .min_h(px(self.sizes.chip_height)).px(px(self.sizes.chip_padding_x))
            .when(active, |chip| chip.bg(palette.selected).border_color(palette.selected_border)
                .font_weight(FontWeight::MEDIUM))
            .when(!active, |chip| chip.bg(gpui::transparent_black())
                .border_color(gpui::transparent_black()).text_color(color(&self.theme.text_secondary)))
    }

    fn toggle(
        &self,
        id: &'static str,
        title: &'static str,
        on: bool,
        action: Action,
        cx: &Context<Page>,
    ) -> gpui::Stateful<Div> {
        let s = self.sizes;
        let knob = (s.switch_height - 6.).max(1.);
        self.button(id, "", Some(action), cx)
            .min_h(px(s.switch_height)).h(px(s.switch_height)).w(px(s.switch_width))
            .rounded_full().p(px(2.)).justify_start()
            .bg(color(if on { &self.theme.accent } else { &self.theme.tertiary }))
            .border_color(if on { color(&self.theme.accent) } else { self.palette.control_border })
            .child(div().relative().left(px(if on { s.switch_width - 6. - knob } else { 0. }))
                .flex_none().size(px(knob)).rounded_full()
                .bg(if on { gpui::white() } else { color(&self.theme.text_muted) }))
            .tooltip(settings_help(title.into(), self.theme.clone()))
    }

    fn capture(&self, profile: &SaveProfile, cx: &Context<Page>) -> Div {
        let finish = [
            ("shot-copy", tr("复制", "Copy")),
            ("shot-copy-save", tr("复制并快存", "Copy and Quick Save")),
            ("shot-quick", tr("快存", "Quick Save")),
            ("shot-pin", tr("贴图", "Pin")),
            ("shot-copy-pin", tr("复制并贴图", "Copy and Pin")),
        ];
        let choices = widgets::segmented(self.palette).children(
            finish.into_iter().enumerate().map(|(index, (id, label))| {
                self.choice(id, label, profile.finish == index as u8, Action::Finish(index as u8), cx)
            })
        );
        let finish = widgets::row(true, false, self.sizes)
            .child(self.label(tr("截图完成动作", "When a capture is finished")))
            .child(choices)
            .child(widgets::description(self.palette).child(tr(
                "下次截图时，按回车、双击选区或点 ✓ 执行此动作。⌘C 始终只复制。",
                "Press Return, double-click the selection or click ✓ on your next capture. ⌘C always copies only.",
            )));
        let on = profile.history;
        let s = self.sizes;
        let track = self.toggle("shot-history", tr("保留截图历史", "Keep screenshot history"),
            on, Action::History(!on), cx);
        let history = widgets::row(false, false, s)
            .child(widgets::label_column(false)
                .child(self.label(tr("保留截图历史", "Keep screenshot history")))
                .child(widgets::description(self.palette).child(if on {
                    tr("将保存的截图和贴图加入图库，并记住上次保存目录。",
                        "Add saved captures and pins to the gallery and remember the last save folder.")
                } else {
                    tr("保存后将清除上次保存目录。已有图库记录和录屏不受影响。",
                        "Saving clears the last save folder. Existing gallery entries and recordings stay.")
                })))
            .child(track);
        widgets::page_column()
            .child(self.group(tr("选区截图", "Region capture"), [finish.into_any_element()]))
            .child(self.group(tr("图库", "Gallery"), [history.into_any_element()]))
    }

    fn path_row(&self, page: &Page, title: &'static str, path: &str, button: gpui::Stateful<Div>) -> AnyElement {
        let value = gpui::StyledText::new(path.to_owned());
        #[cfg(debug_assertions)]
        if page.isolated && page.base.as_ref().is_some_and(|base| base.directory == path) {
            page.directory_layout.replace(Some(value.layout().clone()));
        }
        #[cfg(not(debug_assertions))]
        let _ = page;
        widgets::row(self.narrow, false, self.sizes)
            .child(widgets::label_column(self.narrow).child(self.label(title))
                .child(widgets::description(self.palette).id(title).w_full().overflow_hidden()
                    .whitespace_nowrap().text_ellipsis().child(value)
                    .tooltip(settings_help(path.to_owned(), self.theme.clone()))))
            .child(button)
            .into_any_element()
    }

    fn save(
        &self,
        page: &Page,
        profile: &SaveProfile,
        preview: Result<String, String>,
        cx: &Context<Page>,
    ) -> Div {
        let s = self.sizes;
        let available = page.can_leave(cx) && page.interactive();
        let mut folders = vec![self.path_row(
            page, tr("本地目录", "Local folder"), &profile.directory,
            self.button("shot-directory", tr("选择…", "Choose…"), available.then_some(Action::Choose), cx),
        )];
        if let Some(recent) = profile.recent.as_deref().filter(|_| profile.history) {
            folders.push(self.path_row(
                page, tr("上次保存", "Last saved in"), recent,
                self.button("shot-recent", tr("使用上次位置", "Use last folder"), available.then_some(Action::Recent), cx),
            ));
        }
        let folder_note = if page.dirty(cx) {
            tr("更改目录前，请先保存或取消当前修改。", "Save or cancel your changes before switching folders.")
        } else {
            tr("更改目录会立即生效。", "Folder changes take effect immediately.")
        };
        let pattern = widgets::row(true, false, s)
            .child(div().w_full().flex().items_center().gap(px(8.))
                .child(div().min_w_0().flex_1().child(self.label(tr("文件名模板", "Name template"))))
                .child(self.button("shot-reset", tr("恢复默认", "Reset name"), Some(Action::ResetPattern), cx)))
            .child(div().w_full().min_w_0().child(page.pattern.clone()))
            .child(widgets::description(self.palette)
                .child("{date}   {date:yyyy-MM-dd}   {time}   {width}   {height}"));
        let sample = match preview {
            Ok(name) => div().id("shot-preview").min_w_0()
                .when(self.narrow, |row| row.w_full().flex_none())
                .when(!self.narrow, |row| row.flex_1()).whitespace_nowrap().text_ellipsis()
                .text_size(px(13.)).text_color(color(&self.theme.text))
                .tooltip(settings_help(name.clone(), self.theme.clone())).child(name).into_any_element(),
            Err(error) => widgets::description(self.palette)
                .when(self.narrow, |row| row.w_full())
                .when(!self.narrow, |row| row.flex_1())
                .text_color(color(&self.theme.error)).child(error).into_any_element(),
        };
        let sample = widgets::row(self.narrow, false, s)
            .child(widgets::description(self.palette).child(tr("示例 1920 × 1080", "Example 1920 × 1080")))
            .child(sample);
        let format = widgets::row(self.narrow, false, s)
            .child(widgets::label_column(self.narrow)
                .child(self.label(tr("快存格式", "Quick Save format")))
                .child(widgets::description(self.palette).child(tr(
                    "透明图片保留 PNG，重名时自动追加编号。",
                    "Transparent images stay PNG. Duplicate names get a number.",
                ))))
            .child(widgets::segmented(self.palette).flex_none()
                .child(self.choice("shot-png", "PNG", !profile.jpeg, Action::Jpeg(false), cx))
                .child(self.choice("shot-jpeg", "JPEG", profile.jpeg, Action::Jpeg(true), cx)));
        let mut formats = vec![format.into_any_element()];
        if profile.jpeg {
            formats.push(widgets::row(self.narrow, false, s)
                .child(widgets::label_column(self.narrow).child(self.label(tr("JPEG 质量", "JPEG quality"))))
                .child(div().min_w_0().when(self.narrow, |d| d.w_full())
                    .when(!self.narrow, |d| d.w(px(s.control_width)))
                    .children(page.quality.clone()))
                .into_any_element());
        }
        widgets::page_column()
            .child(self.group(tr("快速保存  ⌃⌘S", "Quick Save  ⌃⌘S"), folders)
                .child(widgets::note(folder_note, self.palette)))
            .child(self.group(tr("文件命名", "File naming"), [pattern.into_any_element(), sample.into_any_element()]))
            .child(self.group(tr("图片格式", "Image format"), formats))
    }
}

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div().flex_1().min_w_0().min_h_0().flex().flex_col();
        let Some(tokens) = self.tokens.as_ref() else { return root };
        let t = tokens.theme(self.dark);
        let sizes = &tokens.settings;
        let palette = SettingsPalette::new(t);
        let geometry = SettingsGeometry::new(window.viewport_size().width.into(), sizes);
        let ui = Surface {
            theme: t,
            sizes,
            palette,
            enabled: !self.busy && !self.editing(cx),
            generation: self.generation,
            narrow: geometry.stack_controls || geometry.row_inner_width < 440.,
        };
        let dirty = self.dirty(cx);
        let mut valid = false;
        let content = match (self.tab, self.values(cx)) {
            (Some(Tab::Record), _) => {
                valid = self.recording.is_some();
                ui.recording(self.recording.as_ref(), cx)
            }
            (Some(tab), Some(profile)) => {
                let preview = shot::preview_save_name(&profile);
                valid = preview.is_ok();
                match tab {
                    Tab::Capture => ui.capture(&profile, cx),
                    Tab::Save => ui.save(self, &profile, preview, cx),
                    Tab::Record => unreachable!(),
                }
            }
            _ => widgets::page_column()
                .child(widgets::note(
                    tr("未能加载保存设置。可重新加载，或打开独立窗口修复配置。",
                        "Reload the settings or open the separate editor to repair the configuration."),
                    palette,
                ))
                .child(div().flex().child(ui.button(
                    "shot-repair", tr("修复设置…", "Repair settings…"),
                    self.interactive().then_some(Action::Repair), cx,
                ))),
        };
        let status = match &self.message {
            Some((error, text)) => (*error, text.clone()),
            None if self.busy => (false, tr("正在处理…", "Working…").into()),
            None if dirty => (false, tr("请保存或取消修改后再切换页面。", "Save or cancel before switching pages.").into()),
            None => (false, String::new()),
        };
        let reload = if dirty { tr("取消", "Cancel") } else { tr("重新加载", "Reload") };
        let footer = div().flex_none().min_w_0().flex().items_center().gap(px(8.)).py(px(10.))
            .px(px(geometry.content_padding)).border_t_1().border_color(palette.row_border)
            .child(div().min_w_0().flex_1().child(widgets::description(palette)
                .when(status.0, |d| d.text_color(color(&t.error))).child(status.1)))
            .child(ui.button("shot-cancel", reload, Some(Action::Reload), cx))
            .child(ui.button("shot-apply", tr("保存", "Save"), (dirty && valid).then_some(Action::Save), cx));
        root.child(div().id("shot-settings-body").min_h_0().min_w_0().flex_1()
                .overflow_y_scroll().track_scroll(&self.scroll).smooth_wheel("shot-settings-body", &self.scroll, cx)
                .px(px(geometry.content_padding)).py(px(16.)).child(content))
            .child(footer)
    }
}
