//! Keep capture and its menu together, without taking space from the native
//! caption's search, drag region or window controls.

use super::*;
use crate::fusion_tools::{menu_entries, Tool, CAPTURE};

pub(super) struct ButtonLayout {
    main: f32,
    arrow: f32,
    label: bool,
}

impl ButtonLayout {
    pub(super) fn new(width: f32, icon: f32) -> Self {
        let label = width >= 380.;
        let text = if i18n::is_english() { 52. } else { 30. };
        Self {
            main: if label { icon + text } else { icon },
            arrow: if width >= 220. { 22. } else { 0. },
            label,
        }
    }

    pub(super) fn width(&self) -> f32 {
        self.main + self.arrow
    }
}

impl ClipboardPreview {
    fn capture_menu(&mut self, button: Option<(i32, i32, i32, i32)>, cx: &mut Context<Self>) {
        if let Some(host) = self.model.host().filter(|host| host.capture_enabled()) {
            self.close_more_menu(cx);
            let menu = ClipboardMenu::Commands(menu_entries(&host.hotkey_binding_statuses()));
            if let Some(button) = button {
                self.open_menu_at(menu, MenuAnchor::Button(button), cx);
            } else {
                self.open_menu(menu, cx);
            }
        }
    }

    pub(super) fn launch_capture_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        if self.exit_pending || self.list_dialog_open() {
            return;
        }
        let Some(host) = self.model.host().filter(|host| host.capture_enabled()) else {
            return;
        };
        self.cancel_native_hover();
        self.close_more_menu(cx);
        self.close_menu(cx);
        // HostState retires the session before capturing and reports failures
        // in a toast, even if the clipboard window is no longer visible.
        cx.background_executor()
            .spawn(async move {
                let _ = host.launch_fusion(tool.action);
            })
            .detach();
    }

    pub(super) fn capture_button(
        &self,
        layout: ButtonLayout,
        t: &ThemeTokens,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let l = &self.tokens.layout;
        let tint = color(&t.text);
        let hover = color(&t.hover);
        let button = |id: &'static str, width: f32| {
            div()
                .id(id)
                .flex_none()
                .w(px(width))
                .h(px(l.chip_height))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(4.))
                .rounded(px(l.chip_radius))
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        };
        let tooltip = tr(
            "区域截图 · 右键打开截图工具",
            "Capture region · Right-click for tools",
        );
        div()
            .flex_none()
            .w(px(layout.width()))
            .flex()
            .items_center()
            .rounded(px(l.chip_radius))
            .bg(color(&t.secondary))
            .child(
                button("capture-region", layout.main)
                    .child(self.icon(CAPTURE.icon, l.icon_size, tint))
                    .when(layout.label, |button| {
                        button
                            .text_size(px(self.tokens.typography.category_font_size))
                            .text_color(tint)
                            .child(CAPTURE.short())
                    })
                    .tooltip(preference_tooltip(tooltip.into(), t.clone()))
                    .on_click(cx.listener(|this, _, _, cx| this.launch_capture_tool(CAPTURE, cx)))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.capture_menu(None, cx);
                        }),
                    ),
            )
            .when(layout.arrow > 0., |group| {
                let anchor = ButtonAnchor::default();
                group.child(
                    button("capture-tools", layout.arrow)
                        .relative()
                        .child(anchor.track(false, cx))
                        .child(self.icon("chevron-down", l.icon_size, color(&t.text_secondary)))
                        .tooltip(preference_tooltip(
                            tr("截图与录屏", "Capture tools").into(),
                            t.clone(),
                        ))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let button = anchor.bounds()
                                .and_then(|bounds| platform::client_rect_on_screen(window, bounds));
                            this.capture_menu(button, cx)
                        })),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_leaves_room_for_active_category_and_overflow_in_split_view() {
        let tokens = DesignTokens::from_json(crate::preview::TOKENS_JSON).unwrap();
        let l = &tokens.layout;
        for width in [150., 210., 220., 300., 379., 380., 420.] {
            let capture = ButtonLayout::new(width, l.icon_button_size);
            let remaining = width
                - 2. * l.content_padding_x
                - 4.
                - l.icon_button_size
                - capture.width()
                - 3. * l.toolbar_gap;
            assert!(remaining >= l.icon_button_size);
            assert!(capture.main >= l.icon_button_size);
            assert_eq!(capture.label, width >= 380.);
        }
    }
}
