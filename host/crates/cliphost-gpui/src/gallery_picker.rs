//! Gallery-specific date/time controls. SearchInput retains the clipboard's
//! IME and editing behavior. Presets apply immediately, custom ranges on confirmation.
use super::{
    color,
    filter_popover::FilterPopoverGeometry,
    gallery_dates::{DateDraft, Endpoint, Preset},
    preference_tooltip, ClipboardPreview, InputColors, SearchEvent, SearchInput, ThemeTokens,
};
use chrono::{Datelike, Local};
use cliphost_core::i18n::{is_english, tr};
use gpui::{
    div, prelude::*, px, AnyElement, App, Bounds, Context, Div, Entity, FontWeight, Hsla,
    KeyDownEvent, MouseButton, MouseDownEvent, Pixels, SharedString, Subscription, Window,
};

pub(super) enum FilterPanel {
    History {
        fields: [Entity<SearchInput>; 3],
        _subscriptions: Vec<Subscription>,
    },
    Gallery(Box<GalleryPicker>),
}

impl FilterPanel {
    pub(super) fn fields(&self) -> &[Entity<SearchInput>] {
        match self {
            Self::History { fields, .. } => fields,
            Self::Gallery(picker) => &picker.fields,
        }
    }

    pub(super) fn set_colors(&self, mut colors: InputColors, cx: &mut App) {
        if matches!(self, Self::Gallery(_)) {
            colors.background = gpui::transparent_black();
        }
        for input in self.fields() {
            input.update(cx, |input, cx| input.set_colors(colors, cx));
        }
    }
}

pub(super) struct GalleryPicker {
    draft: DateDraft,
    fields: [Entity<SearchInput>; 4],
    scroll: gpui::ScrollHandle,
    _subscriptions: Vec<Subscription>,
    #[cfg(debug_assertions)]
    controls: std::collections::HashMap<&'static str, super::ButtonAnchor>,
}

impl GalleryPicker {
    fn composing(&self, cx: &App) -> bool {
        self.fields
            .iter()
            .any(|field| field.read(cx).is_composing())
    }

    fn probe(&self, _name: &str, _cx: &Context<ClipboardPreview>) -> Option<gpui::Canvas<()>> {
        #[cfg(debug_assertions)]
        if let Some(anchor) = self.controls.get(_name) {
            return Some(anchor.track(false, _cx));
        }
        None
    }

    #[cfg(debug_assertions)]
    pub(super) fn add_diagnostics(&self, value: &mut serde_json::Value) {
        use serde_json::json;
        value["draftTimeFilter"] = json!(self.draft.preset.map_or(-1, Preset::code));
        value["controls"] = json!({});
        for (name, anchor) in &self.controls {
            if let Some(bounds) = anchor.bounds() {
                let p = bounds.center();
                value["controls"][*name] = json!([f32::from(p.x), f32::from(p.y)]);
            }
        }
    }
}

fn endpoint(index: usize) -> Endpoint {
    if index < 2 {
        Endpoint::Start
    } else {
        Endpoint::End
    }
}

impl ClipboardPreview {
    pub(super) fn open_gallery_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let draft = self.gallery.filter.draft();
        let t = self.tokens.theme(self.dark);
        let hints = ["YYYY-MM-DD", "00:00", "YYYY-MM-DD", "23:59"];
        let fields: [_; 4] = std::array::from_fn(|i| {
            let field = self.make_field(draft.fields[i].clone(), hints[i], window, cx);
            field.update(cx, |input, cx| input.set_metrics(24., 13., 1., cx));
            field
        });
        let subscriptions = fields
            .iter()
            .enumerate()
            .map(|(i, field)| {
                cx.subscribe_in(field, window, move |this, _, event, _, cx| {
                    if let (Some(FilterPanel::Gallery(picker)), SearchEvent::Changed(text)) =
                        (&mut this.filter_panel, event)
                    {
                        picker.draft.edit(i, text.clone());
                        cx.notify();
                    }
                })
            })
            .collect();
        let panel = FilterPanel::Gallery(Box::new(GalleryPicker {
            draft,
            fields,
            scroll: gpui::ScrollHandle::new(),
            _subscriptions: subscriptions,
            #[cfg(debug_assertions)]
            controls: [
                "today", "day1", "day2", "day7", "day14", "day30", "all", "confirm", "cancel",
                "prev", "next", "start", "end", "follow", "fromTime", "toTime",
            ]
            .into_iter()
            .map(|name| (name, super::ButtonAnchor::default()))
            .collect(),
        }));
        panel.set_colors(
            InputColors {
                background: gpui::transparent_black(),
                foreground: color(&t.text),
                placeholder: color(&t.text_muted),
                border: color(&t.border_secondary),
                selection: color(&t.tab_active),
                caret: color(&t.accent),
            },
            cx,
        );
        self.filter_panel = Some(panel);
        self.focus.focus(window);
        cx.notify();
    }

    fn edit_dates(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut DateDraft),
    ) {
        let Some(FilterPanel::Gallery(picker)) = &mut self.filter_panel else {
            return;
        };
        if picker.composing(cx) {
            return;
        }
        change(&mut picker.draft);
        for (field, text) in picker.fields.iter().zip(&picker.draft.fields) {
            if field.read(cx).text() != text {
                field.update(cx, |input, cx| input.set_text(text.clone(), window, cx));
            }
        }
        self.focus.focus(window);
        cx.notify();
    }

    fn confirm_dates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FilterPanel::Gallery(picker)) = &self.filter_panel else {
            return;
        };
        if !picker.composing(cx) && self.gallery.apply_dates(&picker.draft, cx).is_ok() {
            self.close_filter_panel(window, cx);
        }
    }

    fn focus_date_field(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(FilterPanel::Gallery(picker)) = &mut self.filter_panel else {
            return;
        };
        if picker.draft.follow_now && index >= 2 {
            return;
        }
        picker.draft.set_active(endpoint(index));
        picker.scroll.set_offset(gpui::point(px(0.), px(0.)));
        picker.fields[index].update(cx, |field, cx| {
            field.focus_handle().focus(window);
            field.select_all_text(cx);
        });
        cx.notify();
    }

    pub(super) fn gallery_picker_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(FilterPanel::Gallery(picker)) = &self.filter_panel else {
            return false;
        };
        if picker.composing(cx) {
            return false;
        }
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        if modifiers.number_of_modifiers() != u8::from(key == "tab" && modifiers.shift) {
            return false;
        }
        match key {
            "escape" | "enter" if event.is_held => {}
            "escape" => self.close_filter_panel(window, cx),
            "enter" => self.confirm_dates(window, cx),
            "tab" => {
                let count = if picker.draft.follow_now { 2 } else { 4 };
                let current = picker
                    .fields
                    .iter()
                    .position(|f| f.read(cx).focus_handle().is_focused(window));
                let index = match (current, modifiers.shift) {
                    (Some(i), true) => (i + count - 1) % count,
                    (Some(i), false) => (i + 1) % count,
                    (None, true) => count - 1,
                    (None, false) => 0,
                };
                self.focus_date_field(index, window, cx);
            }
            "pageup" | "pagedown" => {
                self.edit_dates(window, cx, |d| {
                    d.shift_month(if key == "pageup" { -1 } else { 1 })
                });
            }
            _ => return false,
        }
        window.prevent_default();
        true
    }
}

// The native clipboard may be as small as 300 x 250 DIP. When the calendar
// cannot sit alongside the fields, keep the actions outside the scroll area.
#[derive(Clone, Copy)]
struct Layout {
    columns: bool,
    compact: bool,
    split_presets: bool,
    padding: f32,
    day_height: f32,
}

impl Layout {
    fn new(width: f32, height: f32) -> Self {
        let columns = width >= 536. && height >= 350.;
        let compact = height < 280.;
        Self {
            columns,
            compact,
            split_presets: width < 370.,
            padding: if columns {
                14.
            } else if compact {
                8.
            } else if width < 330. {
                10.
            } else {
                12.
            },
            day_height: if compact {
                // Padding and actions take 54 DIP, calendar chrome another 46.
                // Keep the month arrows and all six weeks visible together.
                ((height - 100.) / 6.).floor().clamp(18., 24.)
            } else if columns || height >= 505. {
                28.
            } else {
                24.
            },
        }
    }
}

#[derive(Clone, Copy)]
struct Palette {
    surface: Hsla,
    muted: Hsla,
    text: Hsla,
    stroke: Hsla,
    divider: Hsla,
    hover: Hsla,
    calendar: Hsla,
    accent: Hsla,
    on_accent: Hsla,
    range: Hsla,
}

impl Palette {
    fn new(t: &ThemeTokens, dark: bool) -> Self {
        let mut accent = color(&t.accent);
        // A solid button needs more contrast than the theme's outline color.
        if !dark {
            accent.l = accent.l.min(0.46);
        }
        Self {
            surface: color(&t.surface),
            muted: color(&t.text_muted),
            text: color(&t.text),
            stroke: color(&t.border_secondary),
            divider: color(&t.border),
            hover: color(&t.tertiary),
            calendar: color(&t.background),
            accent,
            on_accent: if accent.l > 0.6 {
                gpui::black()
            } else {
                gpui::white()
            },
            range: accent.opacity(if dark { 0.20 } else { 0.13 }),
        }
    }
}

impl ClipboardPreview {
    pub(super) fn gallery_picker_view(
        &self,
        picker: &GalleryPicker,
        button: Bounds<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let size = window.viewport_size();
        let geometry = FilterPopoverGeometry::below(
            size.width.into(),
            size.height.into(),
            button.bottom_right(),
            630.,
            size.height.into(),
        );
        let layout = Layout::new(geometry.width, geometry.height);
        let theme = self.tokens.theme(self.dark);
        let p = Palette::new(theme, self.dark);
        let error = picker.draft.confirm().err();
        let controls = div()
            .flex()
            .flex_col()
            .gap(px(if layout.columns {
                9.
            } else if layout.compact {
                3.
            } else {
                6.
            }))
            .when(layout.columns, |d| {
                d.w(px((geometry.width * 0.40).floor())).flex_none()
            })
            .when(layout.columns, |d| {
                d.child(
                    div()
                        .text_color(if error.is_some() {
                            color(&theme.error)
                        } else {
                            p.muted
                        })
                        .text_size(px(12.))
                        .child(error.unwrap_or(tr("可选择日期和时间", "Choose dates and times"))),
                )
            })
            .child(self.gallery_endpoint(picker, Endpoint::Start, p, layout, window, cx))
            .child(self.gallery_endpoint(picker, Endpoint::End, p, layout, window, cx))
            .child(self.gallery_follow(picker, p, layout, cx))
            .when(layout.columns, |d| {
                d.child(self.gallery_date_actions(picker, error, p, layout, cx))
            });
        let content = div()
            .flex()
            .flex_col()
            .flex_none()
            .child(self.gallery_presets(picker, p, layout, cx))
            .child(
                div()
                    .flex()
                    .gap(px(if layout.columns { 14. } else { 8. }))
                    .when(!layout.columns, |d| d.flex_col())
                    .child(controls)
                    .child(self.gallery_calendar(picker, p, layout, cx)),
            );
        let card = div()
            .id("gallery-picker")
            .absolute()
            .top(px(geometry.top))
            .left(px(geometry.left))
            .w(px(geometry.width))
            .max_h(px(geometry.height))
            .p(px(layout.padding))
            .flex()
            .flex_col()
            .bg(p.surface)
            .border_1()
            .border_color(p.stroke)
            .rounded(px(12.))
            .shadow_lg()
            .text_size(px(13.))
            .text_color(p.text)
            .line_height(px(18.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .id("gallery-picker-scroll")
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&picker.scroll)
                    .child(content),
            )
            .when(!layout.columns, |d| {
                d.child(
                    self.gallery_date_actions(picker, error, p, layout, cx)
                        .mt(px(if layout.compact { 5. } else { 9. })),
                )
            });
        div()
            .id("gallery-picker-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.close_filter_panel(window, cx);
                    cx.stop_propagation();
                }),
            )
            .child(card)
            .into_any_element()
    }

    fn gallery_presets(
        &self,
        picker: &GalleryPicker,
        p: Palette,
        layout: Layout,
        cx: &mut Context<Self>,
    ) -> Div {
        let margin = px(if layout.compact { 4. } else { 10. });
        let mut rows = div()
            .flex()
            .flex_col()
            .gap(px(if layout.compact { 4. } else { 5. }))
            .pb(margin)
            .mb(margin)
            .border_b_1()
            .border_color(p.divider);
        for presets in Preset::ALL.chunks(if layout.split_presets { 4 } else { 7 }) {
            let mut row = div().flex().items_center().gap(px(5.));
            for &preset in presets {
                let name = match preset {
                    Preset::Today => "today",
                    Preset::All => "all",
                    Preset::Last(1) => "day1",
                    Preset::Last(2) => "day2",
                    Preset::Last(7) => "day7",
                    Preset::Last(14) => "day14",
                    Preset::Last(_) => "day30",
                };
                let selected = picker.draft.preset == Some(preset);
                let chip = div()
                    .id(name)
                    .relative()
                    .h(px(if layout.columns {
                        30.
                    } else if layout.compact {
                        22.
                    } else {
                        27.
                    }))
                    .flex()
                    .items_center()
                    .justify_center()
                    .min_w_0()
                    .whitespace_nowrap()
                    .when(!layout.columns, |chip| chip.flex_1())
                    .when(layout.columns, |chip| chip.px(px(10.)))
                    .when(!layout.columns && preset == Preset::Last(1), |chip| {
                        chip.min_w(px(55.))
                    })
                    .text_size(px(if layout.columns { 13. } else { 12. }))
                    .font_weight(FontWeight::MEDIUM)
                    .rounded(px(6.))
                    .border_1()
                    .cursor_pointer()
                    .border_color(if selected { p.accent } else { p.divider })
                    .when(selected, |chip| {
                        chip.text_color(p.accent)
                            .bg(p.range)
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!selected, |chip| {
                        chip.hover(move |s| s.bg(p.hover).border_color(p.stroke))
                    })
                    .active(move |s| s.bg(p.range))
                    .children(picker.probe(name, cx))
                    .child(preset.label())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.edit_dates(window, cx, |d| d.select_preset(preset));
                        this.confirm_dates(window, cx);
                    }));
                row = row.child(chip);
            }
            rows = rows.child(row);
        }
        rows
    }

    fn gallery_endpoint(
        &self,
        picker: &GalleryPicker,
        target: Endpoint,
        p: Palette,
        layout: Layout,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let start = target == Endpoint::Start;
        let index = if start { 0 } else { 2 };
        let disabled = !start && picker.draft.follow_now;
        let now = disabled.then(Local::now);
        let active = picker.draft.active == target && !disabled;
        let label = if layout.columns {
            if start {
                tr("开始时间", "START TIME")
            } else {
                tr("结束时间", "END TIME")
            }
        } else if start {
            tr("开始", "Start")
        } else {
            tr("结束", "End")
        };
        let title = div()
            .flex_none()
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(if active { p.accent } else { p.muted })
            .when(!layout.columns, |d| d.w(px(36.)))
            .child(label);
        let mut row = div()
            .flex()
            .items_center()
            .min_w_0()
            .when(!layout.columns, |d| d.flex_1());
        for i in [index, index + 1] {
            let time = i % 2 == 1;
            let icon = if time { "clock" } else { "calendar" };
            let name = ["start", "fromTime", "end", "toTime"][i];
            let field = &picker.fields[i];
            let focused = field.read(cx).focus_handle().is_focused(window);
            let field_width = if time { 46. } else { 94. };
            let entry = div()
                .id(SharedString::from(format!("gallery-{name}")))
                .relative()
                .flex()
                .items_center()
                .h(px(26.))
                .gap(px(3.))
                .rounded(px(4.))
                .when(focused, |d| d.bg(p.hover))
                .when(!disabled, |d| {
                    d.cursor(gpui::CursorStyle::IBeam)
                        .hover(move |s| s.bg(p.hover))
                })
                .children(picker.probe(name, cx))
                .child({
                    let slot = div().flex().w(px(field_width));
                    if let Some(now) = now {
                        slot.child(
                            now.format(if time { "%H:%M" } else { "%Y-%m-%d" })
                                .to_string(),
                        )
                    } else {
                        slot.child(field.clone())
                    }
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .child(self.icon(icon, 15., if active { p.text } else { p.muted }))
                        .when(!time && !disabled, |d| {
                            let scroll = picker.scroll.clone();
                            d.cursor_pointer().on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    this.focus.focus(window);
                                    scroll.scroll_to_bottom();
                                    cx.stop_propagation();
                                }),
                            )
                        }),
                )
                .when(!disabled, |d| {
                    d.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            this.focus_date_field(i, window, cx);
                            cx.stop_propagation();
                        }),
                    )
                });
            if time {
                row = row
                    .child(div().flex_1().min_w(px(5.)))
                    .child(div().w(px(1.)).h(px(14.)).bg(p.divider))
                    .child(div().flex_1().min_w(px(5.)));
            }
            row = row.child(entry);
        }
        div()
            .id(if start {
                "gallery-start-card"
            } else {
                "gallery-end-card"
            })
            .relative()
            .flex()
            .flex_none()
            .rounded(px(9.))
            .border_1()
            .border_color(if active { p.accent } else { p.divider })
            .when(active, |d| d.bg(p.accent.opacity(0.045)))
            .when(layout.columns, |d| {
                d.flex_col().gap(px(4.)).px(px(10.)).py(px(8.))
            })
            .when(!layout.columns, |d| {
                d.items_center()
                    .h(px(if layout.compact { 31. } else { 40. }))
                    .px(px(9.))
                    .gap(px(4.))
            })
            .when(!active && !disabled, |d| {
                d.hover(move |s| s.border_color(p.stroke))
            })
            .child(title)
            .child(row)
            .when(disabled, |d| {
                d.opacity(0.55).child(
                    div()
                        .absolute()
                        .inset_0()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()),
                )
            })
            .when(!disabled, |d| {
                d.capture_any_mouse_down(cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    if event.button == MouseButton::Left {
                        if let Some(FilterPanel::Gallery(picker)) = &mut this.filter_panel {
                            picker.draft.set_active(target);
                            cx.notify();
                        }
                    }
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        this.focus_date_field(index, window, cx);
                        cx.stop_propagation();
                    }),
                )
            })
    }

    fn gallery_follow(
        &self,
        picker: &GalleryPicker,
        p: Palette,
        layout: Layout,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let on = picker.draft.follow_now;
        div()
            .id("gallery-follow-now")
            .relative()
            .flex()
            .items_center()
            .h(px(if layout.compact { 20. } else { 25. }))
            .gap(px(7.))
            .cursor_pointer()
            .text_size(px(12.))
            .text_color(p.muted)
            .hover(move |s| s.text_color(p.text))
            .children(picker.probe("follow", cx))
            .child(
                div()
                    .size(px(15.))
                    .flex_none()
                    .flex()
                    .justify_center()
                    .items_center()
                    .border_1()
                    .rounded(px(4.))
                    .border_color(if on { p.accent } else { p.stroke })
                    .when(on, |d| {
                        d.bg(p.accent).child(self.icon("check", 12., p.on_accent))
                    }),
            )
            .child(tr("结束时间跟随当前时间", "End time follows current time"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.edit_dates(window, cx, DateDraft::toggle_follow)
            }))
    }

    fn gallery_date_actions(
        &self,
        picker: &GalleryPicker,
        error: Option<&'static str>,
        p: Palette,
        layout: Layout,
        cx: &mut Context<Self>,
    ) -> Div {
        let button = |name: &'static str| {
            div()
                .id(name)
                .relative()
                .flex_1()
                .h(px(31.))
                .rounded(px(7.))
                .flex()
                .items_center()
                .justify_center()
                .font_weight(FontWeight::SEMIBOLD)
                .cursor_pointer()
                .children(picker.probe(name, cx))
        };
        let cancel = button("cancel")
            .hover(move |s| s.bg(p.hover))
            .child(tr("取消", "Cancel"))
            .on_click(cx.listener(|this, _, window, cx| this.close_filter_panel(window, cx)));
        let confirm = button("confirm")
            .bg(p.accent)
            .text_color(p.on_accent)
            .child(tr("确认", "Confirm"))
            .when(error.is_some(), |b| b.cursor_default().opacity(0.45))
            .when(error.is_none(), |b| {
                b.hover(|s| s.opacity(0.9))
                    .active(|s| s.opacity(0.75))
                    .on_click(cx.listener(|this, _, window, cx| this.confirm_dates(window, cx)))
            });
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(5.))
            .when_some(error.filter(|_| !layout.columns), |d, message| {
                d.child(
                    div()
                        .text_size(px(12.))
                        .text_color(color(&self.tokens.theme(self.dark).error))
                        .child(message),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(cancel)
                    .child(confirm),
            )
    }

    fn gallery_calendar(
        &self,
        picker: &GalleryPicker,
        p: Palette,
        layout: Layout,
        cx: &mut Context<Self>,
    ) -> Div {
        let draft = &picker.draft;
        let t = self.tokens.theme(self.dark);
        let month = draft.month;
        let label = if is_english() {
            month.format("%B %Y").to_string()
        } else {
            format!("{} 年 {} 月", month.year(), month.month())
        };
        let nav = |name: &'static str, icon: &'static str, hint: &'static str, delta| {
            div()
                .id(name)
                .relative()
                .size(px(if layout.compact { 22. } else { 28. }))
                .rounded(px(6.))
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .hover(move |s| s.bg(p.hover))
                .active(move |s| s.bg(p.range))
                .tooltip(preference_tooltip(hint.into(), t.clone()))
                .children(picker.probe(name, cx))
                .child(self.icon(icon, 16., p.muted))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.edit_dates(window, cx, |d| d.shift_month(delta));
                }))
        };
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .when(!layout.compact, |d| d.mb(px(3.)))
            .child(nav(
                "prev",
                "chevron-left",
                tr("上个月", "Previous month"),
                -1,
            ))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(14.))
                    .child(label),
            )
            .child(nav("next", "chevron-right", tr("下个月", "Next month"), 1));
        let weekdays = if is_english() {
            ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"]
        } else {
            ["日", "一", "二", "三", "四", "五", "六"]
        };
        let mut calendar = div()
            .flex()
            .flex_col()
            .p(px(if layout.compact { 3. } else { 8. }))
            .when(layout.compact, |d| d.line_height(px(16.)))
            .rounded(px(10.))
            .when(layout.columns, |d| d.flex_1().min_w_0())
            .bg(p.calendar)
            .border_1()
            .border_color(p.divider)
            .child(header)
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(if layout.compact { 16. } else { 22. }))
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .children(weekdays.map(|day| div().flex_1().text_center().child(day))),
            );
        let [start, end] = draft.dates();
        let today = Local::now().date_naive();
        for week in draft.days().chunks(7) {
            let mut line = div()
                .relative()
                .flex()
                .my(px(1.))
                .h(px(layout.day_height - 2.));
            // One background per week avoids hairline gaps at fractional DPI.
            if let (Some(first), Some(last)) = (start, end) {
                let left = (first - week[0]).num_days().max(0);
                let right = (last - week[0]).num_days().min(6);
                if left <= right {
                    line = line.child(
                        div()
                            .absolute()
                            .h_full()
                            .left(gpui::relative(left as f32 / 7.))
                            .w(gpui::relative((right + 1 - left) as f32 / 7.))
                            .rounded(px(6.))
                            .bg(p.range),
                    );
                }
            }
            for &day in week {
                let is_start = Some(day) == start;
                let is_end = Some(day) == end;
                let edge = is_start || is_end;
                let overflow = day.month() != month.month();
                let today_mark = day == today && !edge;
                let ink = if edge {
                    p.on_accent
                } else if today_mark {
                    p.accent
                } else if overflow {
                    p.muted.opacity(0.75)
                } else {
                    p.text
                };
                let number = div()
                    .id(("gallery-date", day.num_days_from_ce() as usize))
                    .relative()
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(if layout.compact { 12. } else { 13. }))
                    .text_color(ink)
                    .rounded(px(6.))
                    .cursor_pointer()
                    .when(edge, |d| d.bg(p.accent).font_weight(FontWeight::SEMIBOLD))
                    .when(!edge, |d| d.hover(move |s| s.bg(p.range)))
                    .when(today_mark && !layout.compact, |d| {
                        d.font_weight(FontWeight::SEMIBOLD).child(
                            div()
                                .absolute()
                                .bottom(px(2.))
                                .size(px(3.))
                                .rounded_full()
                                .bg(p.accent),
                        )
                    })
                    .child(day.day().to_string())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.edit_dates(window, cx, |d| d.select_day(day));
                    }));
                line = line.child(number);
            }
            calendar = calendar.child(line);
        }
        calendar
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gallery_picker_keeps_narrow_and_short_windows_scrollable() {
        let small = Layout::new(284., 200.);
        assert!(small.split_presets && small.compact && !small.columns);
        let minimum = Layout::new(284., 208.);
        assert!(100. + 6. * minimum.day_height <= 208.);
        assert!(!Layout::new(404., 518.).columns);
        assert!(!Layout::new(630., 190.).columns);
        assert!(Layout::new(630., 360.).columns);
    }
}
