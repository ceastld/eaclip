//! Collect additional images without starting a file operation. A filter,
//! reload or change of workspace retires this state with the visible list.
use super::*;

pub(super) struct Picker {
    pub(super) tool: Batch,
    pub(super) cursor: usize,
    original: Selection,
}

impl Picker {
    fn allows(&self, entries: &[Row], visible: &[usize], next: &Selection, masked: bool) -> bool {
        if masked {
            return false;
        }
        if next.order.is_empty() {
            return true;
        }
        // Inspect accepts one image for measuring. While picking, the one-image
        // state is a draft for *every* command and can never be dispatched.
        let required = if next.order.len() == 1 {
            Batch::Inspect
        } else {
            self.tool
        };
        selection::available(entries, visible, next, masked).contains(&required)
    }
}

impl Panel {
    pub(super) fn pick_bar(
        &self,
        t: &ThemeTokens,
        pick: &Picker,
        choices: &[Batch],
        cx: &Context<Self>,
    ) -> gpui::Div {
        let generation = self.view_generation;
        let count = self.selection.order.len();
        let enabled = count >= 2 && choices.contains(&pick.tool);
        let (apply, instruction) = match pick.tool {
            Batch::Inspect => (
                tr("对比", "Compare"),
                tr("选择两张图片", "Choose two images"),
            ),
            Batch::Stitch => (
                tr("拼接", "Stitch"),
                tr("按拼接顺序选图", "Choose images in order"),
            ),
            _ => (
                tr("制作 GIF", "Make GIF"),
                tr("按播放顺序选图", "Choose frames in order"),
            ),
        };
        let control = |id: &'static str, title: &'static str, submit: bool| {
            let hover = color(&t.hover);
            div()
                .id(id)
                .flex_none()
                .rounded(px(5.))
                .px(px(9.))
                .line_height(px(26.))
                .text_color(color(if submit { &t.accent } else { &t.text }))
                .bg(color(if submit { &t.selected } else { &t.secondary }))
                .when(submit && !enabled, |b| b.opacity(0.5))
                .when(!submit || enabled, |b| {
                    b.cursor_pointer()
                        .hover(move |e| e.bg(hover))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.finish_pick(submit, generation, window, cx);
                        }))
                })
                .child(title)
        };
        div()
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(8.))
            .py(px(5.))
            .border_t_1()
            .border_color(color(&t.border))
            .bg(color(&t.surface))
            .text_size(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(color(&t.text_secondary))
                    .child(format!("{instruction}  ·  {count}")),
            )
            .child(control("gallery-pick-cancel", tr("取消", "Cancel"), false))
            .child(control("gallery-pick-apply", apply, true))
    }

    pub(super) fn start_pick(
        &mut self,
        tool: Batch,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.view_generation != generation
            || self.pick.is_some()
            || self.pending.is_some()
            || self.menu.is_some()
            || !self.current(cx)
            || !window.is_window_active()
            || self.search.read(cx).is_composing()
            || cx.has_active_drag()
            || !selection::pick_options(
                &self.entries,
                &self.visible,
                &self.selection,
                self.masked(),
            )
            .contains(&tool)
        {
            return;
        }
        let Some(cursor) = self.selection.sole() else {
            return;
        };
        self.pick = Some(Picker {
            tool,
            cursor,
            original: self.selection.clone(),
        });
        self.tools_open = false;
        self.message = None;
        self.view_generation = self.view_generation.wrapping_add(1);
        self.focus.focus(window);
        cx.notify();
    }

    pub(super) fn accept_pick(&mut self, next: &Selection, cx: &mut Context<Self>) -> bool {
        let Some(pick) = &self.pick else { return true };
        if !pick.allows(&self.entries, &self.visible, next, self.masked()) {
            self.message = Some(
                if pick.tool == Batch::Inspect && next.order.len() > 2 {
                    tr(
                        "对比需要两张图片。请先取消一张。",
                        "Compare uses two images. Deselect one first.",
                    )
                } else {
                    tr(
                        "请选择静态图片，最多 128 张，合计不超过 64 MiB。",
                        "Select up to 128 still images totaling at most 64 MiB.",
                    )
                }
                .into(),
            );
            cx.notify();
            return false;
        }
        if let Some(cursor) = next.active {
            self.pick.as_mut().unwrap().cursor = cursor;
        }
        true
    }

    pub(super) fn finish_pick(
        &mut self,
        apply: bool,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pick) = &self.pick else { return };
        if generation != self.view_generation
            || self.menu.is_some()
            || self.pending.is_some()
            || !self.current(cx)
            || !window.is_window_active()
            || self.search.read(cx).is_composing()
            || cx.has_active_drag()
        {
            return;
        }
        if apply && (self.selection.order.len() < 2 || !self.choices().contains(&pick.tool)) {
            self.message = Some(tr("请再选一张静态图片。", "Select another still image.").into());
            cx.notify();
            return;
        }
        let pick = self.pick.take().unwrap();
        self.view_generation = self.view_generation.wrapping_add(1);
        self.message = None;
        self.focus.focus(window);
        if apply {
            self.dispatch_batch(pick.tool, self.view_generation, window, cx);
        } else {
            self.select(pick.original, cx);
            self.keep_selection();
        }
        cx.notify();
    }

    pub(super) fn pick_key(
        &mut self,
        key: &str,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(pick) = &self.pick else { return false };
        let cursor = pick.cursor;
        if matches!(key, "escape" | "enter") {
            self.finish_pick(key == "enter", self.view_generation, window, cx);
            return true;
        }
        if key == "space" {
            self.choose(cursor, true, false, cx);
            if let Some(pick) = &mut self.pick {
                pick.cursor = cursor;
            }
            return true;
        }
        let Some(pos) = self.visible.iter().position(|i| *i == cursor) else {
            return false;
        };
        let columns = self.columns();
        let last = self.visible.len() - 1;
        let next = match key {
            "left" => pos.saturating_sub(1),
            "right" => (pos + 1).min(last),
            "up" => pos.saturating_sub(columns),
            "down" => (pos + columns).min(last),
            "home" => 0,
            "end" => last,
            _ => return false,
        };
        let index = self.visible[next];
        if shift {
            self.choose(index, true, true, cx);
        }
        self.pick.as_mut().unwrap().cursor = index;
        self.scroll
            .scroll_to_item(next / columns, ScrollStrategy::Center);
        cx.notify();
        true
    }
}
