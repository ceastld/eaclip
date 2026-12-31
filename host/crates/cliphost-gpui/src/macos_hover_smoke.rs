// Called only by the isolated Mac visual probe. Use the same shaped ranges
// and hit testing as the card without installing a host or a URL opener.
#[doc(hidden)]
impl ClipboardPreview {
    pub fn exercise_hover_addresses(app: &mut App) {
        use gpui::{
            point, size, AnyWindowHandle, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
            PlatformInput, WindowBounds, WindowOptions,
        };

        assert!(cliphost_core::is_headless());
        assert_eq!(
            std::env::var("EACLIP_MAC_WORKSPACE_VISUAL").as_deref(),
            Ok("1")
        );
        side::Panel::smoke();
        println!("Nonactivating image preview verified both toolbar layouts, copy-only mode and retirement offscreen.");

        struct TextProbe {
            body: String,
            ranges: Vec<std::ops::Range<usize>>,
            scroll: ScrollHandle,
            layout: Rc<RefCell<Option<gpui::TextLayout>>>,
            selected: Rc<Cell<Option<usize>>>,
        }

        impl Render for TextProbe {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let selected = self.selected.clone();
                let (text, layout) = paragraph(
                    self.body.clone(),
                    self.ranges.clone(),
                    gpui::blue(),
                    1,
                    move |i, _, cx| {
                        cx.stop_propagation();
                        selected.set(Some(i));
                    },
                );
                self.layout.replace(Some(layout));
                div()
                    .w(px(260.))
                    .h(px(150.))
                    .block_mouse_except_scroll()
                    .on_any_mouse_down(|_, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                    })
                    .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .id("hover-text-smoke")
                            .w_full()
                            .h_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .child(
                                div()
                                    .w_full()
                                    .text_size(px(13.))
                                    .line_height(px(19.))
                                    .child(text),
                            ),
                    )
            }
        }

        let all = format!(
            "{}\n第一条 🧭 https://one.invalid/path\n{}\n最后一条 https://two.invalid/b",
            "甲".repeat(2047),
            "多行文字用于核对换行以后的点击位置。".repeat(20)
        );
        let pages = pages::Pages::new(&all).unwrap();
        let (body, page) = pages.page(&all, 1, false, false).unwrap();
        let ranges = page.links.iter().map(|l| l.range()).collect::<Vec<_>>();
        assert_eq!(ranges.len(), 2);
        let scroll = ScrollHandle::new();
        let layout = Rc::new(RefCell::new(None));
        let selected = Rc::new(Cell::new(None));
        let probe = TextProbe {
            body,
            ranges: ranges.clone(),
            scroll: scroll.clone(),
            layout: layout.clone(),
            selected: selected.clone(),
        };
        let bounds = Bounds::centered(None, size(px(310.), px(200.)), app);
        let handle = app
            .open_window(
                WindowOptions {
                    titlebar: None,
                    focus: false,
                    show: false,
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                |_, cx| cx.new(|_| probe),
            )
            .unwrap();
        AnyWindowHandle::from(handle)
            .update(app, |_, window, cx| {
                let draw = |window: &mut Window, cx: &mut App| {
                    window.refresh();
                    window.draw(cx).clear();
                };
                draw(window, cx);
                assert!(scroll.max_offset().height > px(0.));
                for (i, range) in ranges.iter().enumerate() {
                    if i == 1 {
                        scroll.set_offset(point(px(0.), -scroll.max_offset().height));
                        draw(window, cx);
                    }
                    let position = {
                        let layout = layout.borrow();
                        let layout = layout.as_ref().unwrap();
                        let pos = layout.position_for_index(range.start + 3).unwrap()
                            + point(px(1.), px(8.));
                        assert!(range.contains(&layout.index_for_position(pos).unwrap()));
                        pos
                    };
                    window.dispatch_input(
                        PlatformInput::MouseMove(MouseMoveEvent {
                            position,
                            ..Default::default()
                        }),
                        cx,
                    );
                    draw(window, cx);
                    window.dispatch_input(
                        PlatformInput::MouseDown(MouseDownEvent {
                            position,
                            button: MouseButton::Left,
                            click_count: 1,
                            ..Default::default()
                        }),
                        cx,
                    );
                    draw(window, cx);
                    window.dispatch_input(
                        PlatformInput::MouseUp(MouseUpEvent {
                            position,
                            button: MouseButton::Left,
                            click_count: 1,
                            ..Default::default()
                        }),
                        cx,
                    );
                    assert_eq!(selected.take(), Some(i));
                    draw(window, cx);
                }
                window.remove_window();
            })
            .unwrap();
        println!(
            "GPUI hovered links followed wrapped text and scrolling without opening a browser."
        );
    }
}
