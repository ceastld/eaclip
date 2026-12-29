//! Explicit one-shot return to the source app. Ordinary Enter and Copy never
//! use this route. The host validates the actual records and target again.
use super::ListEditTarget;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Original,
    WithPlainText,
}

impl Mode {
    pub(crate) fn for_items<'a>(
        favorite: bool,
        rows: impl IntoIterator<Item = (&'a str, bool, i32, usize)>,
    ) -> Option<Self> {
        let mut count = 0;
        let mut files = 0usize;
        let mut mode = Self::WithPlainText;
        for (kind, folder, file_count, paths) in rows {
            count += 1;
            if folder || count > 50 || (favorite && count > 1) {
                return None;
            }
            match kind {
                "TextClipItem" | "HtmlClipItem" | "LinkClipItem" | "QQRichTextItem" | "Text"
                | "Html" | "Link" | "QQRichText" => {}
                "ImageClipItem" | "Image" => mode = Self::Original,
                "FileClipItem" | "File" | "Directory" => {
                    files = files.checked_add(paths.max(file_count.max(1) as usize))?;
                    if files > 50 {
                        return None;
                    }
                    mode = Self::Original;
                }
                _ => return None,
            }
        }
        (count != 0).then_some(mode)
    }

    fn permits(self, plain: bool) -> bool {
        !plain || self == Self::WithPlainText
    }
}

fn shortcut(key: &str, modifiers: &gpui::Modifiers, held: bool) -> Option<bool> {
    (key == "enter"
        && !held
        && modifiers.platform
        && !modifiers.alt
        && !modifiers.control
        && !modifiers.function)
        .then_some(modifiers.shift)
}

fn can_return<T: Eq>(shown: &T, current: Option<T>, mode: Mode, plain: bool) -> bool {
    current.as_ref() == Some(shown) && mode.permits(plain)
}

fn favorite_id<'a>(list: ListEditTarget, sidebar: &'a str, selected: &'a str) -> Option<&'a str> {
    match list {
        ListEditTarget::Favorites => Some(selected),
        ListEditTarget::Sidebar => Some(sidebar),
        ListEditTarget::History => None,
    }
    .filter(|id| !id.is_empty())
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
pub(crate) use native::Selection;

#[cfg(all(target_os = "macos", feature = "fusion"))]
mod native {
    use super::super::{color, tr, ClipboardPreview, HostState};
    use super::*;
    use crate::macos_return::{self, Destination};
    use gpui::{div, prelude::*, px, App, Context, Div, KeyDownEvent, Window};
    use std::sync::Arc;

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(crate) struct Selection {
        pub(crate) ids: Vec<String>,
        pub(crate) favorite: bool,
        pub(crate) mode: Mode,
    }

    impl Selection {
        pub(crate) fn paste_result(
            self,
            host: Arc<HostState>,
            target: Destination,
            result: cliphost_core::host::MacListPaste,
            cx: &mut App,
        ) -> Result<(), String> {
            self.paste_with_batch(host, target, true, Some(result), cx)
        }

        pub(crate) fn paste(
            self,
            host: Arc<HostState>,
            target: Destination,
            plain: bool,
            cx: &mut App,
        ) -> Result<(), String> {
            self.paste_with_batch(host, target, plain, None, cx)
        }

        pub(in crate::view) fn paste_with_batch(
            self,
            host: Arc<HostState>,
            target: Destination,
            plain: bool,
            batch: Option<cliphost_core::host::MacListPaste>,
            cx: &mut App,
        ) -> Result<(), String> {
            if cx.has_active_drag()
                || crate::editor::has_active_input_windows()
                || !host.macos_list_action_ready(batch.as_ref())
                || !can_return(&target, macos_return::destination(&host), self.mode, plain)
            {
                return Err(tr(
                    "粘贴目标或列表已变化，请从目标应用重新唤出。",
                    "The target or list changed. Reopen from the destination app.",
                )
                .into());
            }
            macos_return::paste(host, target, self.ids, self.favorite, plain, batch, cx)
        }
    }

    impl ClipboardPreview {
        fn return_selection(&self, window: &Window, cx: &App) -> Option<Selection> {
            let list = self.macos_list_edit_target(window, cx)?;
            if !self.macos_history_drag_ready(cx)
                || self.phrases.picking_source
                || self.native_drag_over.is_some()
                || cx.has_active_drag()
                || self.image_ocr_pending.is_some()
                || self.main_transition_pending
                || self.editor_is_open(cx)
                || crate::editor::has_active_input_windows()
            {
                return None;
            }
            if list == ListEditTarget::History {
                return self.macos_return_history(cx);
            }
            let view = self.favorites.as_ref()?.read(cx);
            let id = favorite_id(
                list,
                &self.phrases.selected,
                view.macos_return_selected_id(),
            )?;
            if list == ListEditTarget::Sidebar && !self.phrases.return_row_ready(id) {
                return None;
            }
            view.macos_return_favorite(id)
        }

        pub(in crate::view) fn macos_return_key(
            &mut self,
            event: &KeyDownEvent,
            target: &Destination,
            window: &Window,
            cx: &mut Context<Self>,
        ) -> bool {
            let Some(plain) = shortcut(
                &event.keystroke.key,
                &event.keystroke.modifiers,
                event.is_held,
            ) else {
                return false;
            };
            let Some(selection) = self
                .return_selection(window, cx)
                .filter(|s| s.mode.permits(plain))
            else {
                return false;
            };
            let Some(host) = self.model.host() else {
                return false;
            };
            let favorite = selection.favorite;
            if let Err(message) = selection.paste(host, target.clone(), plain, cx) {
                if favorite {
                    if let Some(view) = &self.favorites {
                        view.update(cx, |view, cx| view.macos_return_error(message, cx));
                    }
                } else {
                    self.error = Some(message);
                }
            }
            cx.notify();
            true
        }

        pub(in crate::view) fn macos_return_hint(
            &self,
            target: &Destination,
            window: &Window,
            cx: &App,
        ) -> Div {
            let tokens = self.clipboard_tokens();
            let theme = tokens.theme(self.dark);
            let selection = self.return_selection(window, cx);
            let title = if selection.is_some() {
                tr("粘贴到", "Paste to")
            } else {
                tr("选中列表项后粘贴到", "Select an item to paste to")
            };
            div()
                .flex()
                .flex_none()
                .items_center()
                .h(px(22.))
                .px(px(8.))
                .gap(px(8.))
                .text_size(px(11.))
                .bg(color(&theme.secondary))
                .text_color(color(&theme.text_secondary))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(format!("{title} {}", target.name)),
                )
                .when_some(selection, |bar, selection| {
                    bar.child(
                        div()
                            .flex_none()
                            .text_color(color(&theme.accent))
                            .child("⌘↩"),
                    )
                    .when(selection.mode.permits(true), |bar| {
                        bar.child(div().flex_none().child(tr("纯文本 ⇧⌘↩", "Plain text ⇧⌘↩")))
                    })
                })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_return_shortcut_is_explicit_and_ignores_repeats() {
        let cmd = gpui::Modifiers {
            platform: true,
            ..Default::default()
        };
        let plain = gpui::Modifiers { shift: true, ..cmd };
        assert_eq!(shortcut("enter", &cmd, false), Some(false));
        assert_eq!(shortcut("enter", &plain, false), Some(true));
        assert_eq!(shortcut("enter", &plain, true), None);
        assert_eq!(shortcut("c", &cmd, false), None);
        for m in [
            gpui::Modifiers::default(),
            gpui::Modifiers { alt: true, ..cmd },
            gpui::Modifiers {
                function: true,
                ..plain
            },
            gpui::Modifiers {
                control: true,
                ..cmd
            },
        ] {
            assert_eq!(shortcut("enter", &m, false), None);
        }
    }

    #[test]
    fn macos_return_routes_focus_and_rejects_replaced_targets() {
        use ListEditTarget::*;
        assert_eq!(favorite_id(Sidebar, "side", "page"), Some("side"));
        assert_eq!(favorite_id(Favorites, "side", "page"), Some("page"));
        assert_eq!(favorite_id(Sidebar, "", "page"), None);
        assert_eq!(favorite_id(History, "side", "page"), None);
        let target = ("Editor", 1);
        assert!(can_return(&target, Some(target), Mode::WithPlainText, true));
        assert!(!can_return(
            &target,
            Some(("Editor", 2)),
            Mode::Original,
            false
        ));
        assert!(!can_return(&target, None, Mode::Original, false));
        assert!(!can_return(&target, Some(target), Mode::Original, true));
    }

    #[test]
    fn macos_return_menu_limits_files_records_and_plain_text() {
        let text = ("TextClipItem", false, 0, 0);
        let image = ("ImageClipItem", false, 0, 0);
        let file = ("FileClipItem", false, 20, 1);
        assert_eq!(
            Mode::for_items(false, [text; 50]),
            Some(Mode::WithPlainText)
        );
        assert_eq!(
            Mode::for_items(false, [text, file, image]),
            Some(Mode::Original)
        );
        assert_eq!(Mode::for_items(false, [text; 51]), None);
        assert_eq!(Mode::for_items(false, [file; 3]), None);
        assert_eq!(Mode::for_items(false, []), None);
        assert_eq!(Mode::for_items(true, [text; 2]), None);
        assert_eq!(Mode::for_items(true, [("File", false, 0, 51)]), None);
        assert_eq!(
            Mode::for_items(true, [("Directory", false, 1, 1)]),
            Some(Mode::Original)
        );
        assert_eq!(Mode::for_items(true, [("Text", true, 0, 0)]), None);
        for kind in [
            "Action",
            "QuickerAction",
            "Command",
            "FavoriteClipItem",
            "Steps",
            "",
        ] {
            assert_eq!(Mode::for_items(false, [text, (kind, false, 0, 0)]), None);
        }
        for kind in ["Text", "Html", "QQRichText", "Link"] {
            assert_eq!(
                Mode::for_items(true, [(kind, false, 0, 0)]),
                Some(Mode::WithPlainText)
            );
        }
    }
}
