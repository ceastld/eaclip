//! Temporary text pins. Only copy explicitly selected text or the full working copy.
use super::rich_editor::EditorCopy;
use super::{EditorTextEvent, EditorTextInput};
use crate::{
    crisp_svg::svg, editor_html::html_to_plain_text, input::InputColors, platform,
    preview::DesignTokens, settings::settings_help, view::color,
};
use cliphost_core::{i18n::tr, HostState};
use gpui::{
    div, prelude::*, px, size, App, Bounds, Context, Div, Entity, MouseButton, Stateful,
    Subscription, Task, Timer, Window, WindowBounds, WindowHandle, WindowKind, WindowOptions,
};
use serde_json::{json, Value};
use std::sync::Arc;

#[cfg(all(test, windows, debug_assertions))]
#[path = "text_pin_smoke.rs"]
mod smoke;

pub(crate) struct TextPin {
    input: Entity<EditorTextInput>,
    _subscriptions: [Subscription; 2],
    tokens: DesignTokens,
    dark: bool,
    slot: usize,
    baseline: String,
    copying: bool,
    last_full_copy: Option<String>,
    confirm_close: bool,
    copied: Option<Task<()>>,
    error: Option<String>,
}

fn pin_body(detail: &Value) -> Result<String, String> {
    let kind = detail["kind"].as_str().unwrap_or_default();
    if !matches!(kind, "TextClipItem" | "HtmlClipItem" | "QQRichTextItem") {
        return Err(tr("请选择一条文本记录。", "Select one text item.").into());
    }
    // The history row may contain only a shortened preview or a custom title.
    if let Some(body) = detail["bodyText"].as_str().filter(|s| !s.is_empty()) {
        return Ok(body.to_owned());
    }
    let text = match kind {
        "QQRichTextItem" => detail["imRichSegments"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|segment| segment["text"].as_str())
            .collect(),
        "HtmlClipItem" => html_to_plain_text(detail["htmlData"].as_str().unwrap_or_default()),
        _ => String::new(),
    };
    if text.is_empty() {
        return Err(tr(
            "这条记录没有可编辑的文字。",
            "This item has no editable text.",
        )
        .into());
    }
    Ok(text)
}

fn initial_size(text: &str) -> (f64, f64) {
    // Estimate wrapped lines just for the initial size. Never truncate the editor.
    let mut rows = 0;
    let mut longest = 0;
    for line in text.split('\n') {
        let width: usize = line
            .chars()
            .take(900)
            .map(|c| if c.is_ascii() { 1 } else { 2 })
            .sum();
        longest = longest.max(width);
        rows += width.div_ceil(52).max(1);
        if rows >= 16 {
            break;
        }
    }
    (
        (longest as f64 * 8. + 76.).clamp(236., 492.),
        32. + rows.clamp(2, 16) as f64 * 24.,
    )
}

impl TextPin {
    pub(crate) fn load(host: &HostState, id: &str) -> Result<String, String> {
        pin_body(&host.detail(&json!({ "id": id }))?)
    }

    fn windows(cx: &App) -> impl Iterator<Item = WindowHandle<Self>> {
        cx.windows()
            .into_iter()
            .filter_map(|w| w.downcast::<Self>())
    }

    pub(crate) fn open(
        host: Arc<HostState>,
        tokens: DesignTokens,
        dark: bool,
        body: String,
        cx: &mut App,
    ) -> Result<WindowHandle<Self>, String> {
        let (width, height) = initial_size(&body);
        // Reuse gaps left by closed pins. Counting open windows would place
        // the next one directly over the last pin after an earlier one closes.
        const OFFSETS: [f64; 7] = [0., 36., -36., 72., -72., 108., -108.];
        let mut occupied = [0usize; OFFSETS.len()];
        for handle in Self::windows(cx) {
            if let Ok(pin) = handle.read(cx) {
                occupied[pin.slot] += 1;
            }
        }
        let slot = (0..OFFSETS.len()).min_by_key(|&i| occupied[i]).unwrap();
        let bounds = Bounds::centered(None, size(px(width as f32), px(height as f32)), cx);
        #[cfg(target_os = "macos")]
        let bounds = {
            // The Mac uses creation bounds directly. Offset successive pins
            // like the Windows geometry helper so the previous pin stays reachable.
            let delta = px(OFFSETS[slot] as f32);
            Bounds::new(bounds.origin + gpui::point(delta, delta), bounds.size)
        };
        let hidden = cfg!(debug_assertions) && cliphost_core::is_headless();
        let handle = cx
            .open_window(
                WindowOptions {
                    titlebar: None,
                    kind: WindowKind::Floating,
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(224.), px(80.))),
                    focus: false,
                    show: !cfg!(windows) && !hidden,
                    ..Default::default()
                },
                move |window, cx| {
                    window.set_window_title(tr("文本悬浮窗", "Text pin"));
                    let pin = cx.new(|cx| Self::new(tokens, dark, body, slot, window, cx));
                    let weak = pin.downgrade();
                    window.on_window_should_close(cx, move |_, cx| {
                        weak.update(cx, |pin, cx| pin.can_close(cx)).unwrap_or(true)
                    });
                    pin
                },
            )
            .map_err(|e| e.to_string())?;
        handle
            .update(cx, |pin, window, cx| {
                let result = (|| {
                    platform::register_probe_window(window)?;
                    #[cfg(windows)]
                    {
                        let hwnd = platform::hwnd(window)?.0 as isize;
                        host.register_text_pin_window(hwnd);
                        cx.on_release(move |_, _| host.unregister_text_pin_window(hwnd))
                            .detach();
                    }
                    platform::initialize_centered_geometry(window, (width, height), OFFSETS[slot])?;
                    pin.input.read(cx).focus_handle().focus(window);
                    if !hidden {
                        platform::show(window, true, true)?;
                    }
                    Ok::<(), String>(())
                })();
                if result.is_err() {
                    window.remove_window();
                }
                result
            })
            .map_err(|e| e.to_string())??;
        Ok(handle)
    }

    fn new(
        tokens: DesignTokens,
        dark: bool,
        body: String,
        slot: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            let mut input = EditorTextInput::new_plain(tokens.clone(), dark, false, window, cx);
            input.set_fill_height(true, cx);
            // The parent owns the margins so they can be used for dragging.
            input.set_padding(0., 0., cx);
            input.set_placeholder(tr("输入文字…", "Type here…"), cx);
            input.reset_text(body.clone(), window, cx);
            input
        });
        let subscription =
            cx.subscribe_in(&input, window, |pin, _, event, window, cx| match event {
                EditorTextEvent::Edited { .. } => {
                    pin.confirm_close = false;
                    pin.copied = None;
                    pin.error = None;
                    cx.notify();
                }
                EditorTextEvent::Escape if pin.confirm_close => {
                    pin.confirm_close = false;
                    cx.notify();
                }
                EditorTextEvent::Escape => pin.close(window, cx),
                _ => {}
            });
        // GPUI preserves field focus across app switches. Keep the selection
        // and undo stack, but hide the caret while reading from another app.
        let activation = cx.observe_window_activation(window, |pin, window, cx| {
            pin.style_input(window, cx);
            cx.notify();
        });
        let pin = Self {
            input,
            _subscriptions: [subscription, activation],
            tokens,
            dark,
            slot,
            baseline: body,
            copying: false,
            last_full_copy: None,
            confirm_close: false,
            copied: None,
            error: None,
        };
        pin.style_input(window, cx);
        pin
    }

    fn style_input(&self, window: &Window, cx: &mut Context<Self>) {
        let t = self.tokens.theme(self.dark);
        self.input.update(cx, |input, cx| {
            input.set_metrics(1., self.tokens.typography.font_size.max(15.), 0., cx);
            input.set_colors(
                InputColors {
                    background: color(&t.background),
                    foreground: color(&t.text),
                    placeholder: color(&t.text_muted),
                    border: color(&t.border),
                    selection: color(&t.selected),
                    caret: if window.is_window_active() {
                        color(&t.accent)
                    } else {
                        gpui::transparent_black()
                    },
                },
                cx,
            );
        });
    }

    pub(crate) fn refresh_theme(tokens: &DesignTokens, dark: bool, cx: &mut App) {
        for handle in Self::windows(cx) {
            let _ = handle.update(cx, |pin, window, cx| {
                pin.tokens = tokens.clone();
                pin.dark = dark;
                pin.style_input(window, cx);
                cx.notify();
            });
        }
    }

    fn dirty(&self, cx: &App) -> bool {
        let text = self.input.read(cx).text();
        text != self.baseline && Some(text) != self.last_full_copy.as_deref()
    }

    fn can_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.copying || self.input.read(cx).is_composing() {
            return false;
        }
        if self.dirty(cx) {
            self.confirm_close = true;
            cx.notify();
            return false;
        }
        true
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.can_close(cx) {
            window.remove_window();
        }
    }

    // Exit must not discard a draft or interrupt a clipboard write. If quitting
    // is cancelled, the same inputs and their undo stacks stay mounted.
    pub(crate) fn prepare_exit(cx: &mut App) -> bool {
        for handle in Self::windows(cx) {
            if handle
                .update(cx, |pin, window, cx| {
                    if pin.can_close(cx) {
                        return false;
                    }
                    let _ = platform::show(window, true, true);
                    true
                })
                .unwrap_or(false)
            {
                return false;
            }
        }
        true
    }

    pub(crate) fn set_exit_pending(pending: bool, cx: &mut App) {
        for handle in Self::windows(cx) {
            let _ = handle.update(cx, |pin, _, cx| {
                pin.input
                    .update(cx, |input, cx| input.set_read_only(pending, cx));
            });
        }
    }

    fn copy_snapshot(&self, full: bool, cx: &App) -> Option<(String, bool)> {
        let input = self.input.read(cx);
        if self.copying || input.is_read_only() || input.is_composing() || input.text().is_empty() {
            return None;
        }
        let text = input.text();
        let selection = input.selection().0;
        let all = full || selection.is_empty() || selection == (0..text.len());
        let snapshot = if all { text } else { &text[selection] }.to_owned();
        Some((snapshot, all))
    }

    fn copy(&mut self, full: bool, cx: &mut Context<Self>) {
        let Some((snapshot, all)) = self.copy_snapshot(full, cx) else { return };
        self.copying = true;
        self.confirm_close = false;
        self.copied = None;
        self.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result =
                cx.background_executor()
                    .spawn(async move {
                        cliphost_core::clipboard::write_text(&snapshot).map(|()| snapshot)
                    })
                    .await;
            let _ = this.update(cx, |pin, cx| {
                pin.copying = false;
                match result {
                    Ok(written) => {
                        // A partial copy or a newer edit still needs the close guard.
                        if all {
                            pin.last_full_copy = Some(written);
                        }
                        pin.copied = Some(cx.spawn(async move |this, cx| {
                            Timer::after(std::time::Duration::from_millis(1100)).await;
                            let _ = this.update(cx, |pin, cx| {
                                pin.copied = None;
                                cx.notify();
                            });
                        }));
                    }
                    Err(error) => pin.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn button(&self, id: &'static str, hint: &'static str) -> Stateful<Div> {
        let t = self.tokens.theme(self.dark);
        div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(px(5.))
            .h(px(26.))
            .min_w(px(26.))
            .px(px(5.))
            .rounded(px(5.))
            .text_color(color(&t.text_secondary))
            .cursor_pointer()
            .hover(|s| s.bg(color(&t.neutral_active)).text_color(color(&t.text)))
            .active(|s| s.bg(color(&t.selected)))
            .tooltip(settings_help(hint.into(), t.clone()))
    }

    fn icon(&self, name: &str) -> crate::crisp_svg::CrispSvg {
        svg()
            .path(self.tokens.icons[name].clone())
            .text_color(color(&self.tokens.theme(self.dark).text_secondary))
            .size(px(15.))
            .flex_none()
    }
}

impl Render for TextPin {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.tokens.theme(self.dark);
        let can_copy = !self.input.read(cx).text().is_empty() && !self.copying;
        let tools = div()
            .absolute()
            .right(px(7.))
            .top(px(8.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .when(self.copied.is_none(), |tools| {
                tools.invisible().group_hover("text-pin", |s| s.visible())
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                self.button("pin-close", tr("关闭 (Esc)", "Close (Esc)"))
                    .child(self.icon("close"))
                    .on_click(cx.listener(|pin, _, window, cx| pin.close(window, cx))),
            )
            .child(
                self.button("pin-copy", tr("复制全文", "Copy all text"))
                    .child(if self.copied.is_some() {
                        self.icon("check").text_color(color(&t.accent))
                    } else {
                        self.icon("copy")
                    })
                    .when(!can_copy, |b| b.opacity(0.45).cursor_default())
                    .when(can_copy, |b| {
                        b.on_click(cx.listener(|pin, _, _, cx| pin.copy(true, cx)))
                    }),
            );
        let body = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .pl(px(16.))
            .pr(px(40.))
            .py(px(14.))
            .when(self.confirm_close || self.error.is_some(), |b| b.py(px(6.)))
            .cursor(gpui::CursorStyle::OpenHand)
            // Plain drags inside the field belong to text selection. The field
            // consumes them before they can bubble to the surrounding margin.
            .on_mouse_down(MouseButton::Left, |event, window, cx| {
                let _ = platform::begin_owned_move_at_client(window, event.position);
                cx.stop_propagation();
            })
            .capture_any_mouse_down(|event, window, cx| {
                if event.button == MouseButton::Left && event.modifiers.alt {
                    let _ = platform::begin_owned_move_at_client(window, event.position);
                    cx.stop_propagation();
                }
            })
            .child(self.input.clone())
            .when(!self.confirm_close, |body| body.child(tools));
        div()
            .group("text-pin")
            .capture_action(cx.listener(|pin, _: &EditorCopy, _, cx| {
                cx.stop_propagation();
                pin.copy(false, cx);
            }))
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .font_family(self.tokens.typography.font_family.clone())
            .text_size(px(12.))
            .text_color(color(&t.text))
            .bg(color(&t.background))
            .border_1()
            .border_color(color(if window.is_window_active() {
                &t.accent
            } else {
                &t.border_secondary
            }))
            .child(body)
            .when(self.confirm_close, |root| {
                root.child(
                    div()
                        .flex()
                        .items_center()
                        .flex_none()
                        .px(px(8.))
                        .gap(px(4.))
                        .h(px(36.))
                        .bg(color(&t.secondary))
                        .border_t_1()
                        .border_color(color(&t.border))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(tr("放弃修改？", "Discard changes?")),
                        )
                        .child(
                            self.button("pin-cancel", tr("继续编辑", "Keep editing"))
                                .child(tr("取消", "Cancel"))
                                .on_click(cx.listener(|pin, _, window, cx| {
                                    pin.confirm_close = false;
                                    pin.input.read(cx).focus_handle().focus(window);
                                    cx.notify();
                                })),
                        )
                        .child(
                            self.button(
                                "pin-discard",
                                tr("放弃修改并关闭", "Discard changes and close"),
                            )
                            .text_color(color(&t.error))
                            .child(tr("放弃", "Discard"))
                            .on_click(cx.listener(
                                |pin, _, window, cx| {
                                    if pin.confirm_close
                                        && !pin.copying
                                        && !pin.input.read(cx).is_composing()
                                    {
                                        window.remove_window();
                                    }
                                },
                            )),
                        ),
                )
            })
            .when(!self.confirm_close, |root| {
                root.when_some(self.error.as_ref(), |root, error| {
                    root.child(
                        div()
                            .id("pin-error")
                            .flex_none()
                            .px(px(10.))
                            .py(px(5.))
                            .truncate()
                            .text_color(color(&t.error))
                            .child(error.clone())
                            .tooltip(settings_help(error.clone(), t.clone())),
                    )
                })
            })
    }
}

#[cfg(all(target_os = "macos", debug_assertions, feature = "fusion"))]
impl TextPin {
    pub(crate) fn exercise_mac(host: Arc<HostState>, tokens: DesignTokens, cx: &mut App) {
        use gpui::{AnyWindowHandle, EntityInputHandler};
        assert!(cliphost_core::is_headless());
        let original = "海岸漫步导览\n入口集合 10:00";
        let handle = Self::open(host, tokens, false, original.into(), cx).unwrap();
        let input = handle.update(cx, |pin, _, _| pin.input.clone()).unwrap();
        AnyWindowHandle::from(handle).update(cx, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear();
            assert_eq!(input.read(cx).text(), original);
            let pos = original.find("10:00").unwrap();
            let start = original[..pos].encode_utf16().count();
            input.update(cx, |field, cx| {
                field.replace_text_in_range(Some(start..start + 5), "11:30", window, cx);
                field.set_selection(pos..pos + 5, false, cx);
            });
            window.refresh();
            window.draw(cx).clear();
        }).unwrap();
        handle.update(cx, |pin, window, cx| {
            assert_eq!(pin.baseline, original);
            assert_eq!(pin.copy_snapshot(false, cx), Some(("11:30".to_owned(), false)));
            let (full, all) = pin.copy_snapshot(true, cx).unwrap();
            assert!(all && full == original.replace("10:00", "11:30"));
            assert!(!pin.can_close(cx) && pin.confirm_close);
            pin.last_full_copy = Some(full);
            assert!(pin.can_close(cx));
            window.remove_window();
        }).unwrap();
        println!("Shared GPUI text pin drew on Metal and preserved draft edits, copy selection and close confirmation.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_uses_the_full_body_and_retains_whitespace() {
        let body = format!("  一行\r\n{}\t ", "正文🖋".repeat(8192));
        for kind in ["TextClipItem", "HtmlClipItem", "QQRichTextItem"] {
            assert_eq!(pin_body(&json!({
                "kind":kind,"title":"title","summary":"short","bodyText":body,"htmlData":"<b>other</b>"
            })).unwrap(), body);
        }
    }

    #[test]
    fn pin_rejects_non_text_and_falls_back_to_rich_content_only() {
        assert!(pin_body(&json!({"kind":"ImageClipItem","bodyText":"ocr"})).is_err());
        assert!(pin_body(&json!({"kind":"TextClipItem","summary":"short"})).is_err());
        assert_eq!(
            pin_body(&json!({"kind":"HtmlClipItem","htmlData":"<b>文字</b>"})).unwrap(),
            "文字"
        );
        assert_eq!(
            pin_body(&json!({"kind":"QQRichTextItem","imRichSegments":[
                {"text":"甲"},{"path":"image.png"},{"text":"乙"}
            ]}))
            .unwrap(),
            "甲乙"
        );
    }

    #[test]
    fn pin_fits_short_notes_and_caps_long_lines_and_many_rows() {
        assert_eq!(initial_size("短句"), (236., 80.));
        assert_eq!(initial_size(&"文".repeat(5000)), (492., 416.));
        assert_eq!(initial_size(&"line\n".repeat(1000)), (236., 416.));
    }
}
