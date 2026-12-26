//! 图库卡片的右键上下文。已有选区按原顺序处理，主动挑图时不接管鼠标。
use super::{tools::MenuOrigin, SettingsView};
use gpui::{
    anchored, deferred, div, prelude::*, px, AnyElement, Context, Corner, Edges, MouseButton,
    MouseDownEvent, Window,
};

#[derive(Debug, PartialEq, Eq)]
enum ContextSelection {
    Ignore,
    KeepOrder,
    Single,
}

fn context_selection(key: &str, chosen: &[String], picking: bool) -> ContextSelection {
    if picking {
        ContextSelection::Ignore
    } else if chosen.len() > 1 && chosen.iter().any(|selected| selected == key) {
        ContextSelection::KeepOrder
    } else {
        ContextSelection::Single
    }
}

impl SettingsView {
    pub(super) fn history_card_context(
        &mut self,
        key: &str,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.history.items.iter().any(|item| item.key == key) {
            return;
        }
        match context_selection(key, &self.history.chosen, self.history.tools.pick.is_some()) {
            ContextSelection::Ignore => return,
            // 不调用普通单击逻辑，否则会清空多选或改变 Shift 范围的锚点。
            ContextSelection::KeepOrder => {}
            ContextSelection::Single => self.history_set_single(Some(key.to_owned()), cx),
        }
        window.focus(&self.history.focus);
        self.history.tools.context_position = event.position;
        self.history.tools.menu = Some(MenuOrigin::Context);
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn history_context_layer(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.history.tools.menu != Some(MenuOrigin::Context) || self.history.tools.pick.is_some()
        {
            return None;
        }
        let margin = px(8.);
        let opened_at = self.history.tools.context_position;
        let panel = div()
            .id("history-context-layer")
            .occlude()
            .max_h((window.viewport_size().height - margin - margin).max(px(1.)))
            .overflow_y_scroll()
            .on_mouse_down_out(cx.listener(move |view, event: &MouseDownEvent, _, cx| {
                // 允许同一次右击直接切换到另一张卡片。普通点击只收起菜单。
                if view.history.tools.menu == Some(MenuOrigin::Context)
                    && view.history.tools.context_position == opened_at
                {
                    view.history.tools.menu = None;
                    if event.button != MouseButton::Right {
                        cx.stop_propagation();
                    }
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|view, _, _, cx| {
                    view.history.tools.menu = None;
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(self.history_context_menu(cx));
        Some(
            deferred(
                anchored()
                    .anchor(Corner::TopLeft)
                    .position(opened_at)
                    .snap_to_window_with_margin(Edges::all(margin))
                    .child(panel),
            )
            .with_priority(1)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_context_keeps_order_for_members_and_replaces_for_unselected_cards() {
        let chosen: Vec<String> = vec!["third".into(), "first".into(), "second".into()];
        for key in &chosen {
            assert_eq!(
                context_selection(key, &chosen, false),
                ContextSelection::KeepOrder
            );
        }
        assert_eq!(
            context_selection("other", &chosen, false),
            ContextSelection::Single
        );
        assert_eq!(
            context_selection("first", &[], false),
            ContextSelection::Single
        );
        assert_eq!(
            context_selection("other", &chosen[..1], false),
            ContextSelection::Single
        );
    }

    #[test]
    fn history_context_ignores_cards_while_picking_sources() {
        let chosen: Vec<String> = vec!["one".into(), "two".into()];
        for key in ["one", "other"] {
            assert_eq!(
                context_selection(key, &chosen, true),
                ContextSelection::Ignore
            );
        }
    }
}
