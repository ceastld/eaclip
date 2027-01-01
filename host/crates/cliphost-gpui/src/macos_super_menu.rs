//! The list owns one nonactivating child. The original click supplies the
//! display, anchor and lifetime. Switching categories changes only the model.
use super::*;
use platform::popup;

fn expired() -> String {
    tr(
        "超级菜单已关闭，请重新打开。",
        "The Super menu has closed. Open it again.",
    )
    .into()
}

pub(crate) struct Opening {
    host: Arc<HostState>,
    generation: i32,
    click: Option<popup::ContextAnchor>,
    display: gpui::DisplayId,
    frame: (i32, i32, i32, i32),
    pub(super) point: (f32, f32),
}

impl Drop for Opening {
    fn drop(&mut self) {
        // Also cancels an unfinished root or category load. A replacement
        // click has a different opening generation and retains its binding.
        self.host.cancel_macos_list_super_menu(self.generation);
    }
}

impl Opening {
    // Capture installs the event monitor even before a child exists. Drop it
    // on an asynchronous load failure, but keep a newer, still-live click.
    pub(crate) fn clear_expired(pending: &mut Option<Self>) {
        if pending.as_ref().is_some_and(|opening| {
            !opening
                .host
                .macos_list_super_menu_attached(opening.generation)
        }) {
            *pending = None;
        }
    }

    pub(crate) fn capture(host: Arc<HostState>, window: &Window, cx: &App) -> Result<Self, String> {
        let owner = platform::host_window_id(window)?;
        if owner == 0 || host.host_hwnd() != owner {
            return Err(expired());
        }
        let click = popup::ContextAnchor::capture(window).ok_or_else(expired)?;
        Self::start(host, click.anchor(), Some(click), cx)
    }

    fn start(
        host: Arc<HostState>,
        anchor: popup::Anchor,
        click: Option<popup::ContextAnchor>,
        cx: &App,
    ) -> Result<Self, String> {
        let display = cx
            .displays()
            .into_iter()
            .find(|d| u32::from(d.id()) == anchor.display)
            .ok_or_else(expired)?
            .id();
        let (frame, point) =
            list_popup_frame(anchor.work.tuple(), (anchor.trigger.0, anchor.trigger.1))
                .ok_or_else(expired)?;
        let generation = host.request_macos_list_super_menu()?;
        Ok(Self {
            host,
            generation,
            click,
            display,
            frame,
            point,
        })
    }

    fn matches(&self, state: &Value) -> bool {
        state["macosListMenu"] == true
            && state["macosListGeneration"] == self.generation
            && matches!(state["action"].as_str(), Some("favor" | "clipboard"))
    }

    fn options(&self) -> WindowOptions {
        let options = popup::options(Some(self.display), self.frame);
        #[cfg(debug_assertions)]
        if self.click.is_none() && fixture() {
            return WindowOptions {
                show: true,
                ..options
            };
        }
        options
    }

    fn attach(&mut self, window: &mut Window) -> Result<(), String> {
        #[cfg(debug_assertions)]
        if self.click.is_none() && fixture() {
            return Ok(());
        }
        let click = self.click.take().ok_or_else(expired)?;
        let (_, _, w, h) = self.frame;
        // As on Windows, the transparent area closes the menu. It never
        // passes a dismissal click through to a pasteable list item.
        popup::Target::Context(self.display, click).present(
            window,
            self.frame,
            vec![(0., 0., w as f32, h as f32)],
        )
    }
}

#[cfg(debug_assertions)]
fn fixture() -> bool {
    cliphost_core::is_headless()
        && std::env::var("EACLIP_MAC_WORKSPACE_VISUAL").as_deref() == Ok("1")
}

impl SuperMenuWindow {
    pub(crate) fn show_list_menu(
        existing: &mut Option<WindowHandle<Self>>,
        pending: &mut Option<Opening>,
        host: Arc<HostState>,
        tokens: DesignTokens,
        dark: bool,
        cx: &mut App,
    ) -> Result<(), String> {
        let state = host.super_menu_state_detail();
        let Some(key) = SessionKey::from_state(&state) else {
            return Ok(());
        };
        if state["macosListMenu"] != true {
            return Err(expired());
        }
        if !key.is_current(&host) {
            return Ok(());
        }
        // A category may arrive through either the worker or the chrome
        // command. Reuse the attachment and never sample the pointer again.
        if let Some(handle) = *existing {
            let reused = handle
                .update(cx, |menu, window, cx| {
                    if !menu.opening.as_ref().is_some_and(|o| o.matches(&state)) {
                        return false;
                    }
                    menu.sync(state.clone(), cx);
                    window.focus(&menu.focus);
                    true
                })
                .unwrap_or(false);
            if reused {
                return Ok(());
            }
        }
        if !pending.as_ref().is_some_and(|o| o.matches(&state)) {
            if let Some(generation) = state["macosListGeneration"].as_i64() {
                host.cancel_macos_list_super_menu(generation as i32);
            }
            return Err(expired());
        }
        if let Some(handle) = existing.take() {
            let _ = handle.update(cx, |menu, window, cx| menu.close_attached(window, cx));
        }
        let mut opening = pending.take().ok_or_else(expired)?;
        let handle = Self::create_window(opening.options(), host.clone(), tokens, dark, cx)?;
        let result = handle
            .update(cx, |menu, window, cx| {
                let source = platform::host_window_id(window)?;
                if source == 0
                    || !host.macos_list_super_menu_attached(opening.generation)
                    || !key.is_current(&host)
                {
                    return Err(expired());
                }
                opening.attach(window)?;
                host.set_super_menu_hwnd(source);
                menu.source_hwnd = source as i64;
                menu.opening = Some(opening);
                menu.sync(state, cx);
                window.focus(&menu.focus);
                menu.watch_attachment(window, cx);
                cx.notify();
                Ok(())
            })
            .map_err(|e| e.to_string())
            .and_then(|result| result);
        if let Err(error) = result {
            let _ = handle.update(cx, |menu, window, cx| menu.close_attached(window, cx));
            return Err(error);
        }
        *existing = Some(handle);
        Ok(())
    }

    pub(super) fn close_attached(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.opening = None;
        self.retire(cx);
        popup::close_menu(window);
    }

    fn favorite_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        if self.category != Category::Favor || self.busy || self.columns.is_empty() {
            return false;
        }
        let index = self.columns.len() - 1;
        if key == "left" && index > 0 {
            self.cascade.cancel();
            self.column_tasks.remove(&index);
            let (parent, _) = self.columns[index].requested();
            let previous = &self.columns[index - 1];
            self.favorite_cursor = previous
                .items
                .iter()
                .position(|node| node["id"] == parent)
                .map(|row| (previous.entry, row));
            self.columns.pop();
            cx.notify();
            return true;
        }
        let column = &self.columns[index];
        if column.loading || column.pending.is_some() {
            return key != "tab";
        }
        let entry = column.entry;
        let selected = self
            .favorite_cursor
            .filter(|(e, _)| *e == entry)
            .map(|(_, row)| row);
        if matches!(key, "up" | "down") {
            let selectable = |(_, node): &(usize, &Value)| {
                enabled(node) && (primary_invokes(node) || expandable(node))
            };
            let rows = column.items.iter().enumerate();
            let next = if key == "up" {
                rows.take(selected.unwrap_or(column.items.len()))
                    .rev()
                    .find(selectable)
            } else {
                rows.skip(selected.map_or(0, |i| i + 1)).find(selectable)
            };
            if let Some((row, _)) = next {
                self.cascade.cancel();
                self.favorite_cursor = Some((entry, row));
                crate::smooth_wheel::scroll_handle(("super-column", entry), cx).scroll_to_item(row);
                cx.notify();
            } else if key == "down" && column.cursor.is_some() {
                self.more(index, cx);
            }
            return true;
        }
        let Some(row) = selected else {
            return false;
        };
        let Some(node) = column.items.get(row).filter(|node| enabled(node)).cloned() else {
            return false;
        };
        if matches!(key, "enter" | "ctrl-c") && primary_invokes(&node) {
            self.invoke_or_confirm(index, node, false, cx);
            return true;
        }
        if matches!(key, "enter" | "right") && expandable(&node) {
            let y = self.row_anchor(index, row, column.anchor_y);
            self.open_column(index, node, false, y, cx);
            return true;
        }
        false
    }

    fn watch_attachment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| loop {
            gpui::Timer::after(Duration::from_millis(30)).await;
            let live = this.update_in(cx, |menu, window, cx| {
                let Some(opening) = menu.opening.as_ref() else {
                    return false;
                };
                let owner_live = menu.host.macos_list_super_menu_attached(opening.generation);
                #[cfg(debug_assertions)]
                let isolated = fixture();
                #[cfg(not(debug_assertions))]
                let isolated = false;
                let attached = isolated || popup::local_pointer(window).is_some();
                let current = menu.session.as_ref().is_some_and(|key| menu.current(key));
                if !attached || !owner_live || (!current && menu.category_task.is_none()) {
                    menu.close_attached(window, cx);
                    return false;
                }
                while let Some(key) = popup::take_key(window) {
                    if key == "escape" {
                        menu.close_attached(window, cx);
                        return false;
                    }
                    if !current || menu.busy {
                        continue;
                    }
                    if menu.favorite_key(key, cx) {
                        continue;
                    }
                    if matches!(key, "left" | "right" | "tab") {
                        let next = menu
                            .category
                            .adjacent(&menu.visible_categories, if key == "left" { -1 } else { 1 });
                        if next != menu.category {
                            menu.change_category(next, cx);
                        }
                    } else if key == "ctrl-c" && menu.category == Category::Clipboard {
                        menu.activate(cx);
                    } else {
                        menu.handle_key(key, true, false, cx);
                    }
                }
                true
            });
            if !matches!(live, Ok(true)) {
                break;
            }
        })
        .detach();
    }
}

#[cfg(debug_assertions)]
impl SuperMenuWindow {
    /// In the isolated workspace the production chrome pump is absent.
    /// Supply a display-local click, then drive the real GPUI tab and close button.
    pub(crate) async fn exercise_mac_list_menu(
        host: &Arc<HostState>,
        tokens: &DesignTokens,
        cx: &mut gpui::AsyncApp,
    ) {
        use gpui::{point, AnyWindowHandle, Timer};
        assert!(fixture());
        host.request_show();
        let mut pending = Some(
            cx.update(|app| {
                let display = app.primary_display().unwrap().id();
                Opening::start(
                    host.clone(),
                    popup::Anchor {
                        work: popup::Rect(0, 0, 990, 660),
                        trigger: popup::Rect(470, 624, 1, 1),
                        display: u32::from(display),
                    },
                    None,
                    app,
                )
                .unwrap()
            })
            .unwrap(),
        );
        let generation = pending.as_ref().unwrap().generation;
        let mut existing = None;
        for _ in 0..200 {
            Timer::after(Duration::from_millis(20)).await;
            if SessionKey::from_state(&host.super_menu_state_detail()).is_none() {
                continue;
            }
            cx.update(|app| {
                Self::show_list_menu(
                    &mut existing,
                    &mut pending,
                    host.clone(),
                    tokens.clone(),
                    false,
                    app,
                )
            })
            .unwrap()
            .unwrap();
            if existing.is_some() {
                break;
            }
        }
        let handle = existing.expect("Super Menu was not presented");
        assert!(pending.is_none());
        let target = AnyWindowHandle::from(handle);
        Timer::after(Duration::from_millis(420)).await;
        let redraw = |cx: &mut gpui::AsyncApp| {
            target
                .update(cx, |_, window, app| {
                    window.refresh();
                    window.draw(app).clear();
                })
                .unwrap();
        };
        redraw(cx);
        let (old, old_presentation, tab, initial) = handle
            .update(cx, |menu, window, _| {
                assert_eq!(menu.category, Category::Favor);
                assert!(menu.favorite_cursor.is_none());
                assert_eq!(
                    menu.visible_categories,
                    [Category::Favor, Category::Clipboard]
                );
                assert!(menu.source_hwnd != 0 && !menu.columns[0].items.is_empty());
                let size = window.viewport_size();
                let strip = menu.strip_rect((size.width.into(), size.height.into()));
                assert!(strip.height > 0.);
                let icons = menu.strip_mode(size.width.into()) == StripMode::Icons;
                let x = strip.x
                    + STRIP_PADDING
                    + 1.
                    + strip_tab_width(Category::Favor, icons)
                    + STRIP_TAB_GAP
                    + strip_tab_width(Category::Clipboard, icons) / 2.;
                let _ = popup::fixture_snapshot(window, "super-favorites-light.png");
                (
                    menu.session.clone(),
                    menu.value_presentation,
                    point(px(x), px(strip.y + strip.height / 2.)),
                    (strip.x, strip.y, strip.width),
                )
            })
            .unwrap();
        handle
            .update(cx, |menu, _, cx| {
                assert!(menu.favorite_key("down", cx));
                let first = menu.favorite_cursor.expect("first favorite");
                assert!(menu.favorite_key("down", cx));
                assert_ne!(menu.favorite_cursor, Some(first));
                assert!(menu.favorite_key("up", cx));
                assert_eq!(menu.favorite_cursor, Some(first));
            })
            .unwrap();
        redraw(cx);
        popup::fixture_click(target, tab, cx);
        for _ in 0..200 {
            Timer::after(Duration::from_millis(20)).await;
            if handle
                .update(cx, |menu, _, _| {
                    menu.category == Category::Clipboard
                        && !menu.clips.is_empty()
                        && menu.preview.is_some()
                })
                .unwrap()
            {
                break;
            }
        }
        // Deliver the duplicate chrome notification after the worker. The
        // original click has already been consumed and cannot be reused.
        cx.update(|app| {
            Self::show_list_menu(
                &mut existing,
                &mut pending,
                host.clone(),
                tokens.clone(),
                false,
                app,
            )
        })
        .unwrap()
        .unwrap();
        assert!(existing == Some(handle));
        redraw(cx);
        Timer::after(Duration::from_millis(180)).await;
        let close = handle
            .update(cx, |menu, window, _| {
                assert_eq!(menu.category, Category::Clipboard);
                assert!(menu.favorite_cursor.is_none());
                assert!(
                    !menu.clips.is_empty() && menu.preview.is_some(),
                    "{}",
                    menu.status
                );
                let id = text(&menu.clips[0], "id");
                assert!(menu.clip_matches(&menu.session, menu.value_presentation, 0, &id));
                assert!(!menu.clip_matches(&old, old_presentation, 0, &id));
                assert!(!menu.clip_matches(&menu.session, menu.value_presentation, 0, "obsolete"));
                assert!(!old.as_ref().unwrap().is_current(host));
                let size = window.viewport_size();
                let strip = menu.strip_rect((size.width.into(), size.height.into()));
                assert_eq!((strip.x, strip.y, strip.width), initial);
                if let Some(file) = popup::fixture_snapshot(window, "super-menu-light.png") {
                    // Synthetic input tests the GPUI hitboxes. Verify the actual
                    // Metal pixels separately, including panels at screen y=0.
                    let bitmap = image::open(file).unwrap().to_rgba8();
                    let scale_x = bitmap.width() as f32 / f32::from(size.width);
                    let scale_y = bitmap.height() as f32 / f32::from(size.height);
                    assert!((scale_x - scale_y).abs() < 0.01);
                    let hub = menu.column_rects.borrow()[&1];
                    let opaque = |x: f32, y: f32| {
                        bitmap.get_pixel((x * scale_x) as u32, (y * scale_y) as u32)[3] > 220
                    };
                    assert!(opaque(strip.x + 8., strip.y + strip.height * 0.5));
                    assert!(opaque(strip.x + strip.width - 8., strip.y + strip.height * 0.5));
                    let y = hub.y + hub.height * 0.5;
                    for x in [hub.x, hub.x + hub.width] {
                        let inset = if x == hub.x { 5. } else { -5. };
                        assert!(opaque(x + inset, y) && !opaque(x - inset, y));
                    }
                    assert!(opaque(hub.x + hub.width * 0.5, hub.y + hub.height - 5.));
                    println!("Super Menu painted its full GPUI click regions at the display backing scale.");
                }
                point(
                    px(strip.x + strip.width - STRIP_PADDING - 1. - STRIP_GEAR / 2.),
                    px(strip.y + strip.height / 2.),
                )
            })
            .unwrap();
        popup::fixture_click(target, close, cx);
        Timer::after(Duration::from_millis(90)).await;
        assert!(!host.macos_list_super_menu_attached(generation));
        assert!(SessionKey::from_state(&host.super_menu_state_detail()).is_none());
        println!("Shared GPUI Super Menu switched from favorites to history in one Metal window and rejected a retired row.");
    }
}
