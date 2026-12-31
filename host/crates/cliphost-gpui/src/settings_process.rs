//! Multi-select content for the settings dropdown. The query is local to the
//! popup. Only picking a row or removing a chip edits the persisted list.

use super::{ChoiceLayout, SettingsChoiceDismissal, SettingsChoiceEvent, SettingsChoicePopup};
use crate::{
    crisp_svg::svg,
    input::{InputColors, SearchEvent, SearchInput},
    preview::{DesignTokens, ScrollbarTokens, ThemeTokens},
    process_filters::{load_source_icon, source_icon_element, source_icon_pixels, SourceIcon},
    scrollbar::{ScrollbarState, ScrollbarStyle, ScrollbarTarget},
    settings::{settings_help, settings_tab_direction, text_value, SettingsForm},
    view::color,
};
use cliphost_core::{i18n::tr, HostState};
use gpui::{
    div, prelude::*, px, uniform_list, AnyElement, App, Context, Div, Entity, KeyDownEvent, MouseButton,
    ScrollStrategy, SharedString, Stateful, Subscription, UniformListScrollHandle, Window,
};
use serde_json::{json, Value};
use std::{collections::HashMap, rc::Rc, sync::Arc};

#[path = "settings_process_model.rs"]
mod model;
use model::{names, Choices};

const ROW: f32 = 36.;
const SEARCH: f32 = 40.;
pub(super) const POPUP_HEIGHT: f32 = SEARCH + ROW * 8. + 10.;

pub(super) struct ProcessPicker {
    host: Arc<HostState>,
    choices: Choices,
    loading: bool,
    search: Entity<SearchInput>,
    _subscription: Subscription,
    theme: ThemeTokens,
    glyphs: HashMap<String, String>,
    icons: HashMap<String, Option<SourceIcon>>,
    pending_icons: usize,
    scroll: UniformListScrollHandle,
    bar: ScrollbarState,
    metrics: ScrollbarTokens,
}

impl SettingsChoicePopup {
    pub(in crate::settings) fn init_processes(
        &mut self,
        host: Arc<HostState>,
        value: &str,
        tokens: &DesignTokens,
        theme: &ThemeTokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let search = cx.new(|cx| {
            let mut input = SearchInput::new(window, cx);
            input.set_metrics(30., 13., 0., cx);
            input.set_double_click_clears(false);
            let hint = if cfg!(target_os = "macos") {
                tr("搜索或输入应用名或 Bundle ID", "Search or enter an app name or bundle ID")
            } else {
                tr("搜索进程名或窗口标题", "Search processes or window titles")
            };
            input.set_placeholder(hint, cx);
            input
        });
        self.focus = search.read(cx).focus_handle();
        let subscription = cx.subscribe_in(&search, window, |this, _, event, window, cx| {
            let Some(picker) = this.processes.as_mut() else { return };
            match event {
                SearchEvent::Changed(query) => {
                    picker.filter(query);
                    cx.notify();
                }
                SearchEvent::Submit => {
                    let active = picker.choices.active;
                    this.toggle_process(active, window, cx);
                }
                SearchEvent::Escape => this.dismiss(SettingsChoiceDismissal::Escape, cx),
            }
        });
        let mut picker = ProcessPicker {
            host: host.clone(),
            choices: Choices { selected: names(value), ..Default::default() },
            loading: true,
            search,
            _subscription: subscription,
            theme: theme.clone(),
            glyphs: tokens.icons.clone(),
            icons: HashMap::new(),
            pending_icons: 0,
            scroll: UniformListScrollHandle::new(),
            bar: ScrollbarState::default(),
            metrics: tokens.scrollbar,
        };
        picker.update_colors(theme, cx);
        self.processes = Some(Box::new(picker));
        #[cfg(target_os = "macos")]
        let running = model::running_apps();
        cx.spawn(async move |this, cx| {
            let options = cx.background_executor().spawn(async move {
                #[cfg(target_os = "macos")]
                let options = model::app_options(running, host.macos_source_app_names());
                #[cfg(not(target_os = "macos"))]
                let options = model::load_options(&host);
                options
            }).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(picker) = &mut this.processes {
                    picker.loading = false;
                    picker.choices.load(options, picker.search.read(cx).text());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(in crate::settings) fn process_composing(&self, cx: &App) -> bool {
        self.processes.as_ref().is_some_and(|p| p.search.read(cx).is_composing())
    }

    fn toggle_process(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.state.open || self.process_composing(cx) {
            return;
        }
        let Some(picker) = &mut self.processes else { return };
        let custom = index == picker.choices.visible.len();
        if !picker.choices.toggle(index) {
            return;
        }
        if custom {
            picker.clear(window, cx);
        } else {
            picker.search.update(cx, |input, cx| input.select_all_text(cx));
        }
        self.focus.focus(window);
        cx.emit(SettingsChoiceEvent::Chosen {
            key: self.field_key.clone(),
            value: picker.choices.selected.join(";"),
        });
        cx.notify();
    }

    fn process_keys(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.process_composing(cx) {
            return;
        }
        if let Some(reverse) = settings_tab_direction(event) {
            window.prevent_default();
            cx.stop_propagation();
            self.dismiss(SettingsChoiceDismissal::Tab { reverse }, cx);
            return;
        }
        if event.keystroke.modifiers.number_of_modifiers() != 0 {
            return;
        }
        let Some(picker) = &mut self.processes else { return };
        let choices = &mut picker.choices;
        let count = choices.len();
        if count == 0 {
            return;
        }
        choices.active = match event.keystroke.key.as_str() {
            "up" => (choices.active + count - 1) % count,
            "down" => (choices.active + 1) % count,
            "pageup" => choices.active.saturating_sub(7),
            "pagedown" => (choices.active + 7).min(count - 1),
            _ => return,
        };
        window.prevent_default();
        cx.stop_propagation();
        if choices.active < choices.visible.len() {
            picker.scroll.scroll_to_item(choices.active, ScrollStrategy::Center);
        }
        cx.notify();
    }
}

impl SettingsForm {
    fn remove_process(&mut self, key: &str, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab_locked(cx) || !self.field_visible(key) {
            return;
        }
        let Some(field) = self.field(key) else { return };
        let mut selected = names(&text_value(field));
        selected.retain(|s| !s.eq_ignore_ascii_case(name));
        if let Some(session) = self.choice_popup.as_ref().filter(|s| s.key == key) {
            session.popup.update(cx, |popup, cx| {
                if let Some(picker) = &mut popup.processes {
                    picker.choices.selected.clone_from(&selected);
                    picker.filter(picker.search.read(cx).text());
                    cx.notify();
                }
            });
        }
        self.save(key, json!(selected.join(";")), window, cx);
    }

    pub(in crate::settings) fn process_trigger(
        &self,
        field: &Value,
        t: &ThemeTokens,
        cx: &Context<Self>,
    ) -> AnyElement {
        let key = field["key"].as_str().unwrap_or_default().to_string();
        let (Some(focus), Some(anchor)) = (self.choice_focus.get(&key), self.choice_anchors.get(&key)) else {
            return self.read_only(text_value(field), t);
        };
        let anchor = anchor.clone();
        let popup = self.choice_popup.as_ref().filter(|s| s.key == key).map(|s| s.popup.clone());
        let open = popup.is_some();
        let palette = self.palette(t);
        let disabled = self.leave_locked || self.composing(cx);
        let selected = names(&text_value(field));
        let muted = color(&t.text_muted);
        let chips = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .when(selected.is_empty(), |row| {
                row.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(muted)
                        .child(if cfg!(target_os = "macos") {
                            tr("选择应用或输入应用名、Bundle ID", "Select an app or enter its name or bundle ID")
                        } else {
                            tr("选择或输入进程名", "Select or enter a process name")
                        }),
                )
            })
            .children(selected.into_iter().map(|name| {
                let key = key.clone();
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .max_w_full()
                    .h(px(24.))
                    .pl(px(8.))
                    .gap(px(2.))
                    .rounded(px(5.))
                    .bg(palette.selected)
                    .child(div().min_w_0().truncate().child(name.clone()))
                    .child(
                        div()
                            .id(SharedString::from(format!("remove-process-{key}-{name}")))
                            .size(px(22.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(4.))
                            .tooltip(settings_help(format!("{} {name}", tr("移除", "Remove")), t.clone()))
                            .hover(move |s| s.bg(palette.control_hover))
                            .child(
                                svg()
                                    .path(self.tokens.icons["close"].clone())
                                    .size(px(11.))
                                    .text_color(muted),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.remove_process(&key, &name, window, cx);
                            })),
                    )
            }));
        let key_down = key.clone();
        div()
            .id(SharedString::from(format!("process-trigger-{key}")))
            .relative()
            .w_full()
            .min_w_0()
            .min_h(px(self.tokens.settings.control_height))
            .flex()
            .items_center()
            .gap(px(8.))
            .pl(px(6.))
            .pr(px(10.))
            .py(px(4.))
            .rounded(px(8.))
            .border_1()
            .border_color(if open { palette.focus_border } else { palette.control_border })
            .bg(palette.control)
            .text_color(color(&t.text))
            .text_size(px(13.))
            .track_focus(focus)
            .focus(move |s| s.border_color(palette.focus_border))
            .when(disabled, |s| s.opacity(0.55))
            .when(!disabled, |s| {
                s.cursor_pointer()
                    .when(!open, |s| s.hover(move |s| s.border_color(palette.control_hover_border)))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                        if event.keystroke.modifiers.number_of_modifiers() == 0
                            && matches!(event.keystroke.key.as_str(), "down" | "enter" | "space" | " ")
                        {
                            window.prevent_default();
                            cx.stop_propagation();
                            if !event.is_held {
                                this.toggle_choice(&key_down, window, cx);
                            }
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| this.toggle_choice(&key, window, cx)))
            })
            .child(chips)
            .child(
                svg().path(self.tokens.icons["collapse"].clone()).size(px(13.)).flex_none().text_color(muted),
            )
            .child(
                gpui::canvas(
                    move |bounds, _, cx| {
                        *anchor.lock().unwrap() = Some(bounds);
                        if let Some(popup) = &popup {
                            popup.update(cx, |popup, cx| popup.set_anchor(bounds, cx));
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0()
                .size_full(),
            )
            .into_any_element()
    }
}

impl ProcessPicker {
    pub(super) fn update_colors(&mut self, t: &ThemeTokens, cx: &mut Context<SettingsChoicePopup>) {
        self.theme = t.clone();
        self.search.update(cx, |input, cx| {
            input.set_colors(
                InputColors {
                    background: gpui::transparent_black(),
                    foreground: color(&t.text),
                    placeholder: color(&t.text_muted),
                    border: color(&t.border),
                    selection: color(&t.tab_active),
                    caret: color(&t.accent),
                },
                cx,
            )
        });
    }

    fn filter(&mut self, query: &str) {
        self.choices.filter(query);
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }

    fn clear(&mut self, window: &mut Window, cx: &mut Context<SettingsChoicePopup>) {
        self.search.update(cx, |input, cx| input.set_text(String::new(), window, cx));
        self.filter("");
        cx.notify();
    }

    pub(super) fn populate(
        &self,
        card: Stateful<Div>,
        layout: ChoiceLayout,
        cx: &mut Context<SettingsChoicePopup>,
    ) -> Stateful<Div> {
        let t = &self.theme;
        let muted = color(&t.text_muted);
        let hover = color(&t.secondary);
        let query = self.search.read(cx).text();
        let search = div()
            .w_full()
            .h(px(SEARCH - 4.))
            .flex_none()
            .flex()
            .items_center()
            .px(px(9.))
            .gap(px(8.))
            .border_b_1()
            .border_color(color(&t.border_secondary))
            .child(svg().path(self.glyphs["search"].clone()).size(px(15.)).flex_none().text_color(muted))
            .child(self.search.clone())
            .when(!query.is_empty(), |row| {
                row.child(
                    div()
                        .id("clear-process-search")
                        .size(px(24.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(5.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .tooltip(settings_help(tr("清空搜索", "Clear search").into(), t.clone()))
                        .child(svg().path(self.glyphs["close"].clone()).size(px(12.)).text_color(muted))
                        .on_click(cx.listener(|this, _, window, cx| {
                            if !this.process_composing(cx) {
                                if let Some(p) = &mut this.processes {
                                    p.clear(window, cx);
                                }
                            }
                        })),
                )
            });
        let count = self.choices.visible.len();
        // A short name can match hundreds of other processes. Keep the
        // explicit add action in reach without scrolling past all of them.
        let add = !self.choices.custom.is_empty();
        let extra = if add { ROW + 4. } else { 0. };
        let available = (layout.max_height - SEARCH - 10. - extra).max(1.);
        let rows = (available / ROW).floor().clamp(1., count.max(1) as f32);
        let height = (rows * ROW).min(available);
        let body = div().relative().w_full().h(px(height)).overflow_hidden();
        let body = if count == 0 {
            body.flex().items_center().justify_center().text_size(px(12.)).text_color(muted).child(
                if cfg!(target_os = "macos") {
                    if self.loading {
                        tr("正在加载应用…", "Loading apps…")
                    } else if query.is_empty() {
                        tr("请输入应用名或 Bundle ID", "Enter an app name or bundle ID")
                    } else {
                        tr("没有匹配的应用", "No matching apps")
                    }
                } else if self.loading {
                    tr("正在读取进程…", "Loading processes…")
                } else if query.is_empty() {
                    tr("暂无进程，可输入名称添加", "Enter a process name to add it")
                } else {
                    tr("没有匹配的进程", "No matching processes")
                },
            )
        } else {
            let owner = cx.weak_entity();
            let list = uniform_list(
                "process-options",
                count,
                cx.processor(|this, range: std::ops::Range<usize>, window, cx| {
                    let picker = this.processes.as_mut().unwrap();
                    range.map(|i| picker.row(i, window, cx)).collect::<Vec<_>>()
                }),
            )
            .track_scroll(self.scroll.clone())
            .size_full();
            body.child(list).child(self.bar.render(
                "process-scrollbar",
                ScrollbarTarget::Scroll(self.scroll.0.borrow().base_handle.clone()),
                0,
                ScrollbarStyle { ink: color(&t.text), metrics: self.metrics, always_visible: true },
                Rc::new(move |_, cx| {
                    let _ = owner.update(cx, |_, cx| cx.notify());
                }),
            ))
        };
        card.gap(px(4.))
            .overflow_hidden()
            .on_key_down(cx.listener(SettingsChoicePopup::process_keys))
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .child(search)
            .when(count > 0 || !add, |card| card.child(body))
            .when(add, |card| {
                let label = self.choices.custom.join(tr("、", ", "));
                card.child(
                    self.row_frame(count, cx)
                        .flex_none()
                        .text_color(color(&t.accent))
                        .child(
                            svg()
                                .path(self.glyphs["plus"].clone())
                                .size(px(16.))
                                .flex_none()
                                .text_color(color(&t.accent)),
                        )
                        .child(div().min_w_0().truncate().child(format!("{} {label}", tr("添加", "Add")))),
                )
            })
    }

    fn icon(&mut self, name: &str, window: &Window, cx: &mut Context<SettingsChoicePopup>) -> AnyElement {
        if let Some(Some(icon)) = self.icons.get(name) {
            return source_icon_element(icon, &self.theme.surface);
        }
        // The virtual list requests just the visible rows. Bound Shell work
        // during rapid scrolling and refill from the latest viewport.
        if !cliphost_core::is_headless()
            && self.pending_icons < 4 && !self.icons.contains_key(name)
        {
            self.pending_icons += 1;
            self.icons.insert(name.to_owned(), None);
            let name = name.to_owned();
            let host = self.host.clone();
            let pixels = source_icon_pixels(window.scale_factor());
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(
                        async move { load_source_icon(&host, &name, pixels).ok().map(|icon| (name, icon)) },
                    )
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if let Some(picker) = &mut this.processes {
                        picker.pending_icons -= 1;
                        if let Some((name, icon)) = result {
                            picker.icons.insert(name, Some(icon));
                        }
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        #[cfg(target_os = "macos")]
        return crate::process_filters::macos_source_icon::badge(name, &self.theme);
        #[cfg(not(target_os = "macos"))]
        svg()
            .path(self.glyphs["desktop"].clone())
            .size(px(16.))
            .text_color(color(&self.theme.text_muted))
            .into_any_element()
    }

    fn row_frame(&self, index: usize, cx: &Context<SettingsChoicePopup>) -> Stateful<Div> {
        let active = index == self.choices.active;
        let hover = color(&self.theme.secondary);
        div()
            .id(("process-option", index))
            .w_full()
            .h(px(ROW))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(6.))
            .cursor_pointer()
            .text_size(px(13.))
            .when(active, |r| r.bg(color(&self.theme.tab_active)))
            .hover(move |r| r.bg(hover))
            .on_click(cx.listener(move |this, _, window, cx| this.toggle_process(index, window, cx)))
    }

    fn row(&mut self, index: usize, window: &Window, cx: &mut Context<SettingsChoicePopup>) -> AnyElement {
        let accent = color(&self.theme.accent);
        let option = &self.choices.options[self.choices.visible[index]];
        let name = option.name.clone();
        let selected = self.choices.selected(&name);
        let running = option.running;
        let (label, detail) = if cfg!(target_os = "macos") {
            if !option.title.is_empty() {
                (option.title.clone(), name.clone())
            } else {
                let source = if running {
                    tr("正在运行", "Running")
                } else if selected {
                    tr("已添加", "Saved")
                } else {
                    tr("历史来源", "Recent source")
                };
                (name.clone(), source.to_owned())
            }
        } else {
            let detail = if running { option.title.clone() } else { tr("未运行", "Not running").to_owned() };
            (name.clone(), detail)
        };
        self.row_frame(index, cx)
            .when(cfg!(target_os = "macos"), |row| row.tooltip(settings_help(name.clone(), self.theme.clone())))
            .child(div().size(px(16.)).flex_none().child(self.icon(&name, window, cx)))
            .child(div().min_w_0().max_w_full().truncate().child(label))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.))
                    .when(!running, |s| s.text_right())
                    .text_color(color(&self.theme.text_muted))
                    .child(detail),
            )
            .child(div().size(px(16.)).flex_none().when(selected, |slot| {
                slot.child(
                    svg().path(self.glyphs["check"].clone()).size(px(16.)).flex_none().text_color(accent),
                )
            }))
            .into_any_element()
    }
}
