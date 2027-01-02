use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_hovered_unbound_row_needs_a_plus_button() {
        let first = hint::Row { index: 0, row: 0, entry: 1 };
        let second = hint::Row { row: 1, ..first };
        let mut hover = ButtonHover::default();
        assert_eq!(hover.label(first, None), None);
        assert_eq!(hover.label(first, Some("C")), Some("C"));
        assert!(hover.update(first, true));
        assert_eq!(hover.label(first, None), Some("+"));
        assert_eq!(hover.label(first, Some("C")), Some("C"));
        assert!(hover.update(second, true));
        assert!(!hover.update(first, false)); // A late leave must not hide the new button.
        assert_eq!(hover.label(first, None), None);
        assert_eq!(hover.label(second, None), Some("+"));
        assert_eq!(hover.label(hint::Row { entry: 2, ..second }, None), None);
        assert!(hover.update(second, false));
        assert_eq!(hover.label(second, None), None);
    }

    #[test]
    fn window_switch_uses_only_live_list_rows_by_process() {
        let row = |process: &str, hwnd: i64| {
            json!({
                "role": "window", "payload": {"process": process, "windowHandle": hwnd}
            })
        };
        let mut rows = vec![row("other", 6), row("Edge", 1), row("edge", 2)];
        let target = |rows: &[Value]| switch_target(rows, "EDGE").map(window_handle);
        assert_eq!(target(&rows), Some(1));
        rows[1]["visual"]["window"]["minimized"] = json!(true);
        assert_eq!(target(&rows), Some(2));
        rows.swap(0, 2);
        assert_eq!(target(&rows), Some(2));
        rows[0]["role"] = json!("window-close");
        rows[1]["isEnabled"] = json!(false);
        assert_eq!(target(&rows), None);
        let mut reopened = row("edge", 99);
        reopened["role"] = json!("window-group");
        rows.push(reopened);
        assert_eq!(target(&rows), Some(99));
    }
}

#[derive(Default)]
pub(super) struct ButtonHover(Option<hint::Row>);

impl ButtonHover {
    pub(super) fn update(&mut self, row: hint::Row, hovered: bool) -> bool {
        if hovered {
            self.0.replace(row) != Some(row)
        } else if self.0 == Some(row) {
            self.0 = None;
            true
        } else {
            false
        }
    }

    pub(super) fn label<'a>(&self, row: hint::Row, binding: Option<&'a str>) -> Option<&'a str> {
        binding.or_else(|| (self.0 == Some(row)).then_some("+"))
    }
}

pub(super) struct Editor {
    pub(super) process: String,
    key: String,
    error: Option<String>,
}

pub(super) fn process(node: &Value) -> Option<&str> {
    if !matches!(node["role"].as_str(), Some("window" | "window-group"))
        || window_handle(node) == 0
        || !enabled(node)
    {
        return None;
    }
    node["payload"]["process"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
}

fn switch_target<'a>(rows: &'a [Value], owner: &str) -> Option<&'a Value> {
    // Match the grouped row's primary action even when grouping is disabled.
    let mut matches = rows
        .iter()
        .filter(|row| process(row).is_some_and(|p| p.eq_ignore_ascii_case(owner)));
    let first = matches.next()?;
    if first["visual"]["window"]["minimized"] == true {
        Some(matches.next_back().unwrap_or(first))
    } else {
        Some(first)
    }
}

impl SuperMenuWindow {
    pub(super) fn window_bindings(&self) -> Option<&serde_json::Map<String, Value>> {
        if self.category != Category::Window
            || self.settings_open
            || self.kill_confirm.is_some()
            || self.bookmark_delete.is_some()
            || self.dock_waiting()
        {
            return None;
        }
        self.state["style"]["windowSwitchKeys"].as_object()
    }

    pub(super) fn window_key_label(&self, owner: &str) -> Option<&str> {
        self.state["style"]["windowSwitchKeys"]
            .as_object()?
            .iter()
            .find_map(|(key, value)| {
                value
                    .as_str()?
                    .eq_ignore_ascii_case(owner)
                    .then_some(key.as_str())
            })
    }

    pub(super) fn switch_by_key(
        &mut self,
        key: &str,
        repeat: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if key.len() != 1 || !key.as_bytes()[0].is_ascii_alphanumeric() {
            return false;
        }
        let Some(owner) = self
            .window_bindings()
            .and_then(|keys| keys.get(&key.to_ascii_uppercase()))
            .and_then(Value::as_str)
        else {
            return false;
        };
        // Always consume a reserved digit, even with no live target.
        if !repeat && !self.busy {
            if let Some(node) = self
                .columns
                .first()
                .and_then(|col| switch_target(&col.items, owner))
            {
                self.dispatch_command(node.clone(), json!({"switchWindow": true}), false, cx);
            }
        }
        true
    }

    pub(super) fn edit_window_key(&mut self, node: &Value, cx: &mut Context<Self>) {
        let Some(owner) = process(node) else { return };
        if self.busy || self.category != Category::Window {
            return;
        }
        self.cascade.cancel();
        self.hints.cancel(cx);
        self.active_value = None;
        self.window_key_editor = Some(Editor {
            process: owner.to_owned(),
            key: self.window_key_label(owner).unwrap_or_default().to_owned(),
            error: None,
        });
        self.bind_native_keyboard();
        cx.notify();
    }

    pub(super) fn record_window_key(&mut self, key: &str, cx: &mut Context<Self>) {
        if matches!(key, "Escape" | "escape") {
            self.window_key_editor = None;
        } else if key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric() {
            if let Some(editor) = &mut self.window_key_editor {
                editor.key = key.to_ascii_uppercase();
                editor.error = None;
            }
        }
        cx.notify();
    }

    fn save_window_key(&mut self, clear: bool, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.window_key_editor else {
            return;
        };
        let key = if clear { "" } else { editor.key.as_str() };
        match self.host.settings_form_update(&json!({
            "configId": "menu_global",
            "values": {"WindowSwitchKey": {"process": editor.process, "key": key}}
        })) {
            Ok(_) => {
                self.state["style"] = self.host.super_menu_style();
                self.window_key_editor = None;
                self.bind_native_keyboard();
            }
            Err(error) => editor.error = Some(error),
        }
        cx.notify();
    }

    pub(super) fn window_key_card(
        &self,
        size: (f32, f32),
        anchor: (f32, f32),
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let editor = self.window_key_editor.as_ref()?;
        let t = self.tokens.theme(self.dark);
        let width = 324.0_f32.min((size.0 - EDGE * 2.0).max(1.0));
        let x = anchor.0.clamp(EDGE, (size.0 - width - EDGE).max(EDGE));
        let y = anchor.1.clamp(EDGE, (size.1 - 202.0 - EDGE).max(EDGE));
        let key = &editor.key;
        let owner = self.state["style"]["windowSwitchKeys"][key.as_str()].as_str();
        let hint = if let Some(error) = &editor.error {
            error.clone()
        } else if let Some(previous) = owner.filter(|p| !p.eq_ignore_ascii_case(&editor.process)) {
            format!(
                "{} {previous}",
                tr("保存后将解除原绑定：", "Saving will unbind")
            )
        } else if matches!(key.as_str(), "1" | "2" | "3" | "4" | "5" | "6" | "7") {
            tr(
                "绑定后，该数字不再执行窗口操作。",
                "This digit will replace its window action.",
            )
            .to_owned()
        } else {
            tr(
                "按 A–Z 或 0–9 设置，Esc 取消",
                "Press A–Z or 0–9. Esc cancels.",
            )
            .to_owned()
        };
        let buttons = div()
            .flex()
            .justify_end()
            .gap(px(8.0))
            .when(self.window_key_label(&editor.process).is_some(), |row| {
                row.child(
                    self.button("window-key-remove", tr("解除绑定", "Unbind"))
                        .on_click(cx.listener(|menu, _, _, cx| menu.save_window_key(true, cx))),
                )
            })
            .child(
                self.button("window-key-cancel", tr("取消", "Cancel"))
                    .on_click(cx.listener(|menu, _, _, cx| menu.record_window_key("Escape", cx))),
            )
            .when(!key.is_empty(), |row| {
                row.child(
                    self.button("window-key-save", tr("保存", "Save"))
                        .on_click(cx.listener(|menu, _, _, cx| menu.save_window_key(false, cx))),
                )
            });
        let card = self
            .panel("window-key-editor")
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(width))
            .p(px(16.0))
            .gap(px(10.0))
            .bg(color(&t.background))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().truncate().child(format!(
                "{} · {}",
                tr("应用切换键", "Switch key"),
                editor.process
            )))
            .child(
                div()
                    .flex()
                    .justify_center()
                    .text_size(px(20.0))
                    .child(if key.is_empty() {
                        "—".to_owned()
                    } else {
                        key.clone()
                    }),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(color(&t.text_secondary))
                    .child(hint),
            )
            .child(buttons);
        Some(
            div()
                .id("window-key-layer")
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|menu, _, _, cx| {
                        cx.stop_propagation();
                        menu.record_window_key("Escape", cx);
                    }),
                )
                .child(card)
                .into_any_element(),
        )
    }
}
