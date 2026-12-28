//! 视频文件的独立 GIF 导出会话；参数与播放控制分离，隐藏面板不会中断导出。
use super::{button, command, video_shortcuts, FrameCompletion, FrameWork, VideoView};
use crate::{
    gif_export::GifOptions as Options,
    settings_widgets::{self as widgets, ButtonKind},
    tool_window_chrome::{self as chrome, Chrome},
    toolbar_icons::Icon,
};
use gpui::{div, prelude::*, px, rgb, AnyElement, Context, Div, Stateful, Window};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc,
    },
    time::Duration,
};

#[derive(Clone, Copy)]
enum Change {
    Whole,
    Start,
    End,
    Fps(u32),
    Side(u32),
    Colors(usize),
}

#[derive(Clone, Copy)]
enum Phase {
    Choosing,
    Preparing,
}

struct GifJob {
    cancel: Arc<AtomicBool>,
    progress: Arc<AtomicU32>,
    generation: u64,
    source: PathBuf,
    options: Options,
    phase: Phase,
    report_cancel: bool,
}

impl Drop for GifJob {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

struct GifResult {
    path: PathBuf,
    source: PathBuf,
    generation: u64,
    options: Options,
}

#[derive(Default)]
pub(super) struct GifSession {
    visible: bool,
    options: Options,
    job: Option<GifJob>,
    result: Option<GifResult>,
    feedback: Option<String>,
}

impl VideoView {
    pub(super) fn gif_visible(&self) -> bool {
        self.gif_export.visible
    }

    /// 仅显示导出设置。启动导出仍需用户明确点击另存按钮。
    pub(crate) fn show_gif_options(&mut self) {
        self.hide_recent();
        self.hide_queue();
        self.hide_audio();
        self.show_details = false;
        self.gif_export.visible = true;
    }

    pub(super) fn gif_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        command(
            "video-gif-toggle",
            Icon::Video,
            Some(tr!("转 GIF", "GIF")),
            tr!("将视频片段导出为 GIF", "Export a video clip as GIF"),
            self.gif_export.visible,
            cx,
        )
        .on_click(cx.listener(|view, _, _, cx| {
            if view.prompt_pending {
                return;
            }
            if view.gif_visible() {
                view.hide_gif();
            } else {
                view.show_gif_options();
            }
            cx.notify();
        }))
    }

    pub(super) fn hide_gif(&mut self) {
        self.gif_export.visible = false;
    }

    pub(super) fn reset_gif_for_source(&mut self) {
        self.cancel_gif_export(false);
        self.hide_gif();
        self.gif_export.options.start = Duration::ZERO;
        self.gif_export.options.end = None;
        self.gif_export.result = None;
        self.gif_export.feedback = None;
    }

    pub(super) fn cancel_gif_export(&mut self, report: bool) {
        if let Some(job) = &mut self.gif_export.job {
            // 后台归还准备对象之前继续占用单任务槽，取消不会堆积解码任务。
            job.cancel.store(true, Ordering::Release);
            job.report_cancel |= report;
            if report {
                self.gif_export.feedback =
                    Some(tr!("已请求取消 GIF 导出", "GIF export cancellation requested").into());
            }
        }
    }

    pub(super) fn gif_export_active(&self) -> bool {
        self.gif_export
            .job
            .as_ref()
            .is_some_and(|job| !job.cancel.load(Ordering::Acquire))
    }

    fn gif_options_locked(&self) -> bool {
        self.prompt_pending || self.gif_export.job.is_some()
    }

    fn accept_gif_result(&mut self, cancel: &Arc<AtomicBool>) -> bool {
        let Some(job) = &self.gif_export.job else {
            return false;
        };
        if !Arc::ptr_eq(&job.cancel, cancel) {
            return false;
        }
        let current = job.generation == self.source_generation
            && self.path.as_ref() == Some(&job.source)
            && job.options == self.gif_export.options;
        if !current || cancel.load(Ordering::Acquire) {
            let job = self.gif_export.job.take().expect("matching GIF job");
            if current && job.report_cancel {
                self.gif_export.feedback =
                    Some(tr!("已取消 GIF 导出", "GIF export canceled").into());
            }
            return false;
        }
        true
    }

    fn watch_gif_progress(
        &self,
        cancel: Arc<AtomicBool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |weak, cx| {
            let mut previous = 0;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let running = weak
                    .update_in(cx, |view, _, cx| {
                        if !view.session_active {
                            return false;
                        }
                        let Some(job) = &view.gif_export.job else {
                            return false;
                        };
                        if !Arc::ptr_eq(&job.cancel, &cancel) {
                            return false;
                        }
                        let progress = job.progress.load(Ordering::Acquire) / 100;
                        if progress != previous {
                            previous = progress;
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false);
                if !running {
                    break;
                }
            }
        })
        .detach();
    }

    fn start_gif_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.gif_options_locked() {
            return;
        }
        let source = match self
            .path
            .as_ref()
            .filter(|_| self.submitted_frame.is_some())
        {
            Some(path) => path.clone(),
            None => {
                self.gif_export.feedback = Some(
                    tr!(
                        "请先打开视频并等待画面显示",
                        "Open a video and wait for its picture first"
                    )
                    .into(),
                );
                cx.notify();
                return;
            }
        };
        let options = self.gif_export.options;
        let duration = self
            .player
            .as_ref()
            .map_or(Duration::ZERO, |player| player.position().1);
        if let Err(error) = validate_range(options, duration) {
            self.gif_export.feedback = Some(error);
            cx.notify();
            return;
        }
        let generation = self.source_generation;
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(AtomicU32::new(0));
        self.gif_export.job = Some(GifJob {
            cancel: cancel.clone(),
            progress: progress.clone(),
            generation,
            source: source.clone(),
            options,
            phase: Phase::Choosing,
            report_cancel: false,
        });
        self.gif_export.result = None;
        self.gif_export.feedback = None;
        self.prompt_pending = true;
        let name = suggested_name(&source, options);
        let directory = source.parent().unwrap_or_else(|| Path::new("."));
        let receiver = cx.prompt_for_new_path(directory, Some(&name));
        cx.spawn_in(window, async move |weak, cx| {
            let target = match receiver.await {
                Ok(Ok(Some(path))) => Some(Ok(path)),
                Ok(Ok(None)) | Err(_) => None,
                Ok(Err(error)) => Some(Err(error.to_string())),
            };
            let continuing = weak
                .update_in(cx, |view, window, cx| {
                    view.prompt_pending = false;
                    if !view.accept_gif_result(&cancel) {
                        cx.notify();
                        return false;
                    }
                    match &target {
                        Some(Ok(_)) => {
                            view.gif_export.job.as_mut().expect("current GIF job").phase =
                                Phase::Preparing;
                            view.watch_gif_progress(cancel.clone(), window, cx);
                            cx.notify();
                            true
                        }
                        Some(Err(error)) => {
                            view.gif_export.job.take();
                            view.gif_export.feedback = Some(trf!(
                                "无法打开 GIF 保存对话框：{error}",
                                "Cannot open the GIF save dialog: {error}"
                            ));
                            cx.notify();
                            false
                        }
                        None => {
                            view.gif_export.job.take();
                            cx.notify();
                            false
                        }
                    }
                })
                .unwrap_or(false);
            if !continuing {
                return;
            }
            let Some(Ok(target)) = target else {
                return;
            };
            // 原生选择器等待不持有保活；真实准备到提交/拒绝的整个生命周期持有。
            let _work = Arc::new(FrameWork::begin());
            let preparing_work = _work.clone();
            let preparing_cancel = cancel.clone();
            let prepared = cx
                .background_executor()
                .spawn(async move {
                    let result = (|| {
                        if preparing_cancel.load(Ordering::Acquire) {
                            return Err(tr!("已取消 GIF 导出", "GIF export canceled").to_string());
                        }
                        crate::gif_export::prepare_with_options(
                            &source,
                            &target,
                            crate::gif_export::GifOptions {
                                start: options.start,
                                end: options.end,
                                fps: options.fps,
                                max_side: options.max_side,
                                colors: options.colors,
                            },
                            |value| {
                                if preparing_cancel.load(Ordering::Acquire) {
                                    return false;
                                }
                                if value.is_finite() {
                                    progress.store(
                                        (value.clamp(0., 1.) * 10_000.).round() as u32,
                                        Ordering::Release,
                                    );
                                }
                                !preparing_cancel.load(Ordering::Acquire)
                            },
                        )
                        .map_err(|error| error.to_string())
                    })();
                    FrameCompletion {
                        result,
                        _work: preparing_work,
                    }
                })
                .await;
            let _ = weak.update_in(cx, |view, _, cx| {
                if !view.accept_gif_result(&cancel) {
                    cx.notify();
                    return;
                }
                // 任务Arc、来源代次/路径及全部选项都仍匹配，才允许发布成品。
                let job = view.gif_export.job.as_ref().expect("current GIF job");
                let source = job.source.clone();
                let result = prepared.result.and_then(|prepared| {
                    prepared.commit(&cancel).map_err(|error| error.to_string())
                });
                view.gif_export.job.take();
                match result {
                    Ok(path) => {
                        view.gif_export.result = Some(GifResult {
                            path,
                            source,
                            generation,
                            options,
                        });
                        view.gif_export.feedback = Some(
                            tr!(
                                "GIF 已保存，可查看实际成品",
                                "GIF saved; the exported file is ready to view"
                            )
                            .into(),
                        );
                    }
                    Err(error) => {
                        view.gif_export.feedback =
                            Some(trf!("GIF 导出失败：{error}", "GIF export failed: {error}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn change_gif_options(&mut self, change: Change) {
        if self.gif_options_locked() {
            return;
        }
        let mut options = self.gif_export.options;
        match change {
            Change::Whole => {
                options.start = Duration::ZERO;
                options.end = None;
            }
            Change::Start | Change::End => {
                let Some(frame) = &self.submitted_frame else {
                    self.gif_export.feedback = Some(
                        tr!(
                            "当前没有已提交的画面可标记",
                            "No submitted frame is ready to mark"
                        )
                        .into(),
                    );
                    return;
                };
                match change {
                    Change::Start => options.start = frame.position,
                    Change::End => options.end = Some(frame.position),
                    _ => unreachable!(),
                }
            }
            Change::Fps(fps) => options.fps = fps,
            Change::Side(side) => options.max_side = side,
            Change::Colors(colors) => options.colors = colors,
        }
        let duration = self
            .player
            .as_ref()
            .map_or(Duration::ZERO, |player| player.position().1);
        if let Err(error) = validate_range(options, duration) {
            self.gif_export.feedback = Some(error);
            return;
        }
        if options != self.gif_export.options {
            self.gif_export.options = options;
            self.gif_export.result = None;
            self.gif_export.feedback = None;
        }
    }

    /// 片段标记与播放头使用同一个刻度，缩放窗口时随进度条一起变动。
    pub(super) fn gif_selection(&self, duration: Duration, c: Chrome) -> Option<Div> {
        let (start, end) = selection(self.gif_export.options, duration)?;
        Some(
            div()
                .absolute()
                .left(gpui::relative(start))
                .w(gpui::relative(end - start))
                .min_w(px(2.))
                .bottom(px(2.))
                .h(px(3.))
                .rounded_full()
                .bg(rgb(c.palette.accent)),
        )
    }

    fn gif_setting(
        &self,
        label: &'static str,
        docked: bool,
        choices: &[(&'static str, &'static str, Change)],
        c: Chrome,
        cx: &mut Context<Self>,
    ) -> Div {
        let enabled = !self.gif_options_locked();
        let options = self.gif_export.options;
        let mut group = widgets::segmented(c.surface).w_full();
        for &(id, text, change) in choices {
            let selected = match change {
                Change::Fps(value) => value == options.fps,
                Change::Side(value) => value == options.max_side,
                Change::Colors(value) => value == options.colors,
                _ => unreachable!(),
            };
            group = group.child(
                chrome::segment(id, text, selected, enabled, c)
                    .flex_1()
                    .min_w(px(0.))
                    .px(px(2.))
                    .when(enabled, |item| {
                        item.on_click(cx.listener(move |view, _, _, cx| {
                            view.change_gif_options(change);
                            cx.notify();
                        }))
                    }),
            );
        }
        if docked {
            chrome::field(label, c).gap(px(6.)).child(group)
        } else {
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(chrome::hint(label, c).w(px(56.)).flex_shrink_0())
                .child(group.flex_1().min_w(px(0.)).flex_nowrap())
        }
    }

    fn gif_range(&self, duration: Duration, c: Chrome, cx: &mut Context<Self>) -> Div {
        let options = self.gif_export.options;
        let span = range_duration(options, duration);
        let whole = options.start.is_zero() && options.end.is_none();
        let enabled = !self.gif_options_locked();
        let can_mark = enabled && self.submitted_frame.is_some();
        let mut marks = div().flex().gap_2();
        for (id, label, value, change) in [
            (
                "video-gif-start",
                tr!("设为起点", "Mark start"),
                format_pts(options.start),
                Change::Start,
            ),
            (
                "video-gif-end",
                tr!("设为终点", "Mark end"),
                options
                    .end
                    .map(format_pts)
                    .unwrap_or_else(|| tr!("片尾", "End").into()),
                Change::End,
            ),
        ] {
            marks = marks.child(
                div()
                    .id(id)
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_1()
                    .py_2()
                    .rounded_md()
                    .bg(rgb(c.surface.track))
                    .border_1()
                    .border_color(rgb(c.surface.line))
                    .when(can_mark, |item| {
                        item.cursor_pointer()
                            .hover(move |style| {
                                style
                                    .border_color(rgb(c.palette.accent))
                                    .bg(rgb(c.surface.nav_selected))
                            })
                            .active(|style| style.opacity(0.8))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.change_gif_options(change);
                                cx.notify();
                            }))
                    })
                    .when(!can_mark, |item| item.opacity(0.55))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(value),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(c.palette.muted))
                            .child(label),
                    ),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(chrome::field_label(
                        span.map_or_else(
                            || tr!("截取范围", "Range").to_string(),
                            |d| {
                                let time = format_pts(d);
                                trf!("时长  {time}", "Duration  {time}")
                            },
                        ),
                        c,
                    ))
                    .child(
                        button("video-gif-whole", tr!("整段", "Full video"), whole, cx)
                            .h(px(26.))
                            .when(enabled, |item| {
                                item.on_click(cx.listener(|view, _, _, cx| {
                                    view.change_gif_options(Change::Whole);
                                    cx.notify();
                                }))
                            })
                            .when(!enabled, |item| item.opacity(0.5).cursor_default()),
                    ),
            )
            .child(marks)
            .child(chrome::hint(
                tr!(
                    "用当前画面标记起点或终点。终点帧不计入，时间精度为 0.01 秒。",
                    "Mark the current frame. The end frame is excluded. Timing uses 0.01s steps."
                ),
                c,
            ))
            .when(span.is_some_and(|d| d > Duration::from_secs(60)), |range| {
                range.child(chrome::hint(
                    tr!(
                    "超过 60 秒的 GIF 可能较大，建议缩短片段或降低帧率。",
                    "Clips over 60 seconds may be large. Try a shorter range or a lower frame rate."
                ),
                    c,
                ))
            })
    }

    pub(super) fn gif_panel(
        &self,
        docked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = chrome::chrome(cx);
        let duration = self
            .player
            .as_ref()
            .map_or(Duration::ZERO, |player| player.position().1);
        let can_save =
            !self.gif_options_locked() && self.path.is_some() && self.submitted_frame.is_some();
        let save = chrome::action(
            "video-gif-export",
            tr!("另存 GIF…", "Save GIF…"),
            ButtonKind::Primary,
            can_save,
            c,
        )
        .when(can_save, |item| {
            item.on_click(cx.listener(|view, _, window, cx| {
                view.start_gif_export(window, cx);
            }))
        });
        let mut title = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .h(px(44.))
            .child(chrome::field_label(tr!("导出 GIF", "Export GIF"), c))
            .child(div().flex_1());
        let mut footer = div().flex_shrink_0().px_4().pb_4();
        if docked {
            footer = footer.child(save.w_full().h(px(36.)));
        } else {
            title = title.child(save);
        }
        title = title.child(
            command(
                "video-gif-hide",
                if docked {
                    Icon::ChevronRight
                } else {
                    Icon::Chevron
                },
                Some(tr!("收起", "Hide")),
                tr!("收起设置", "Hide settings"),
                false,
                cx,
            )
            .on_click(cx.listener(|view, _, _, cx| {
                view.hide_gif();
                cx.notify();
            })),
        );

        let range = self.gif_range(duration, c, cx);
        let settings = div()
            .flex()
            .flex_col()
            .gap_2()
            .when(docked, |settings| settings.gap_3())
            .child(self.gif_setting(
                if docked {
                    tr!("帧率 (fps)", "Frame rate (fps)")
                } else {
                    tr!("帧率", "FPS")
                },
                docked,
                &[
                    ("video-gif-fps-5", "5", Change::Fps(5)),
                    ("video-gif-fps-10", "10", Change::Fps(10)),
                    ("video-gif-fps-15", "15", Change::Fps(15)),
                ],
                c,
                cx,
            ))
            .child(self.gif_setting(
                if docked {
                    tr!("最长边 (px)", "Max side (px)")
                } else {
                    tr!("最长边", "Max px")
                },
                docked,
                &[
                    ("video-gif-side-320", "320", Change::Side(320)),
                    ("video-gif-side-640", "640", Change::Side(640)),
                    ("video-gif-side-960", "960", Change::Side(960)),
                    ("video-gif-side-1280", "1280", Change::Side(1280)),
                ],
                c,
                cx,
            ))
            .child(self.gif_setting(
                if docked {
                    tr!("颜色上限", "Color limit")
                } else {
                    tr!("颜色上限", "Colors")
                },
                docked,
                &[
                    ("video-gif-colors-64", "64", Change::Colors(64)),
                    ("video-gif-colors-128", "128", Change::Colors(128)),
                    ("video-gif-colors-256", "256", Change::Colors(256)),
                ],
                c,
                cx,
            ));
        let fields = div()
            .flex()
            .gap_4()
            .when(docked, |fields| fields.flex_col())
            .when(!docked, |fields| fields.flex_wrap())
            .children([range, settings].map(|section| {
                section
                    .min_w(px(0.))
                    .when(!docked, |section| section.flex_grow().flex_basis(px(210.)))
            }));
        div()
            .id("video-gif-panel")
            .flex()
            .flex_col()
            .flex_shrink_0()
            .min_h(px(0.))
            .border_color(rgb(c.surface.line))
            .bg(rgb(c.surface.card))
            .when(docked, |panel| {
                panel.w(px(PANEL_WIDTH)).h_full().border_l_1()
            })
            .when(!docked, |panel| {
                panel
                    .w_full()
                    .h(gpui::relative(0.46))
                    .max_h(px(224.))
                    .border_t_1()
            })
            .child(title)
            .child(chrome::with_scrollbar(
                "gif-options-scroll",
                div()
                    .id("video-gif-settings")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .px_4()
                    .pb_4()
                    .child(fields),
                window,
                cx,
            ))
            .child(self.gif_status(cx).px_4())
            .when(docked, |panel| panel.child(footer))
            .into_any_element()
    }

    pub(super) fn gif_status(&self, cx: &mut Context<Self>) -> Div {
        let p = crate::theme::palette(cx);
        let mut status = div().flex().flex_col().flex_shrink_0().gap(px(4.));
        if self.gif_export.job.is_some() || self.gif_export.feedback.is_some() {
            status = status.py_2();
        }
        if let Some(job) = &self.gif_export.job {
            let canceling = job.cancel.load(Ordering::Acquire);
            let text = if canceling {
                tr!("正在取消 GIF 导出…", "Canceling GIF export…").to_string()
            } else if matches!(job.phase, Phase::Choosing) {
                tr!("请选择 GIF 保存位置", "Choose a GIF destination").to_string()
            } else {
                let value = job.progress.load(Ordering::Acquire).min(10_000);
                status = status.child(chrome::progress(value as usize, 10_000, chrome::chrome(cx)));
                let progress = value / 100;
                trf!("GIF 导出：{progress}%", "GIF export: {progress}%")
            };
            status = status.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(p.muted))
                            .child(text),
                    )
                    .child(
                        button(
                            "video-gif-cancel",
                            tr!("取消导出", "Cancel export"),
                            false,
                            cx,
                        )
                        .opacity(if canceling { 0.45 } else { 1. })
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.cancel_gif_export(true);
                            cx.notify();
                        })),
                    ),
            );
        }
        if let Some(feedback) = &self.gif_export.feedback {
            status = status.child(
                div()
                    .id("video-gif-feedback")
                    .tooltip(widgets::hint(feedback.clone()))
                    .line_clamp(2)
                    .text_ellipsis()
                    .text_size(px(12.))
                    .text_color(rgb(p.muted))
                    .child(feedback.clone()),
            );
        }
        if let Some(result) = self.gif_export.result.as_ref().filter(|result| {
            result.generation == self.source_generation
                && self.path.as_ref() == Some(&result.source)
                && result.options == self.gif_export.options
        }) {
            let path = result.path.clone();
            status = status.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        button(
                            "video-gif-open-result",
                            tr!("查看 GIF", "View GIF"),
                            false,
                            cx,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if view.gif_options_locked() {
                                return;
                            }
                            let current = view.gif_export.result.as_ref().is_some_and(|result| {
                                result.path == path
                                    && result.generation == view.source_generation
                                    && view.path.as_ref() == Some(&result.source)
                                    && result.options == view.gif_export.options
                            });
                            if current {
                                if let Err(error) = crate::file_launch_command::open_image(&path) {
                                    view.gif_export.feedback = Some(trf!(
                                        "无法打开 GIF 成品：{error}",
                                        "Cannot open the exported GIF: {error}"
                                    ));
                                    cx.notify();
                                }
                            }
                        })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(11.))
                            .text_color(rgb(p.muted))
                            .child(result.path.display().to_string()),
                    ),
            );
        }
        status
    }
}

pub(super) const PANEL_WIDTH: f32 = 284.;

fn selection(options: Options, duration: Duration) -> Option<(f32, f32)> {
    if duration.is_zero() || (options.start.is_zero() && options.end.is_none()) {
        return None;
    }
    let start = options.start.as_secs_f64() / duration.as_secs_f64();
    let end = options.end.unwrap_or(duration).as_secs_f64() / duration.as_secs_f64();
    (start < end && end <= 1.).then_some((start as f32, end as f32))
}

fn format_pts(time: Duration) -> String {
    // 显示精度为百分之一秒，避免把 0.599999 秒截断显示为 0.59。
    let time = time.saturating_add(Duration::from_millis(5));
    format!(
        "{}.{:02}",
        video_shortcuts::format_time(time),
        time.as_millis() / 10 % 100
    )
}

fn suggested_name(source: &Path, options: Options) -> String {
    let suffix = if options.start.is_zero() && options.end.is_none() {
        ".gif".to_string()
    } else {
        let end = options
            .end
            .map(|end| end.as_millis().to_string())
            .unwrap_or_else(|| "end".into());
        format!("_{}-{end}.gif", options.start.as_millis())
    };
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    let mut budget = 255_usize.saturating_sub(suffix.encode_utf16().count());
    let stem: String = stem
        .chars()
        .take_while(|character| {
            let units = character.len_utf16();
            if units > budget {
                return false;
            }
            budget -= units;
            true
        })
        .collect();
    let stem = if stem.is_empty() { "Video" } else { &stem };
    format!("{stem}{suffix}")
}

fn range_duration(options: Options, duration: Duration) -> Option<Duration> {
    options
        .end
        .or_else(|| (!duration.is_zero()).then_some(duration))?
        .checked_sub(options.start)
        .filter(|span| !span.is_zero())
}

fn validate_range(options: Options, duration: Duration) -> Result<(), String> {
    if options.end.is_some_and(|end| end <= options.start) {
        return Err(tr!(
            "GIF终点必须晚于起点；标记的终点画面不包含在输出内",
            "GIF end must follow start; the marked end frame is excluded"
        )
        .into());
    }
    if !duration.is_zero()
        && (options.start >= duration || options.end.is_some_and(|end| end > duration))
    {
        return Err(tr!(
            "GIF范围超出当前视频时长",
            "The GIF range exceeds the video duration"
        )
        .into());
    }
    if range_duration(options, duration).is_some_and(|span| span < Duration::from_millis(10)) {
        return Err(tr!(
            "GIF范围至少需要0.01秒，请重新标记起点或终点",
            "The GIF range must be at least 0.01s; mark a new start or end"
        )
        .into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn displayed_marks_round_across_second_and_minute_boundaries() {
        assert_eq!(format_pts(Duration::from_micros(599_999)), "0:00.60");
        assert_eq!(format_pts(Duration::from_millis(59_994)), "0:59.99");
        assert_eq!(format_pts(Duration::from_millis(59_995)), "1:00.00");
    }

    #[test]
    fn timeline_matches_marks_and_omits_unknown_or_whole_ranges() {
        let duration = Duration::from_secs(4);
        let mut options = Options::default();
        assert_eq!(selection(options, duration), None);
        options.start = Duration::from_secs(1);
        assert_eq!(selection(options, Duration::ZERO), None);
        assert_eq!(selection(options, duration), Some((0.25, 1.)));
        options.end = Some(Duration::from_secs(3));
        assert_eq!(selection(options, duration), Some((0.25, 0.75)));
        assert_eq!(selection(options, Duration::from_secs(2)), None);
        options.end = Some(options.start);
        assert_eq!(selection(options, duration), None);
    }

    #[test]
    fn range_rejects_reversed_short_and_out_of_source_marks() {
        let options = Options {
            start: Duration::from_millis(120),
            end: Some(Duration::from_millis(130)),
            ..Options::default()
        };
        let duration = Duration::from_secs(1);
        assert!(validate_range(options, duration).is_ok());
        assert_eq!(
            range_duration(options, duration),
            Some(Duration::from_millis(10))
        );
        for end in [119, 120, 129, 1001] {
            assert!(validate_range(
                Options {
                    end: Some(Duration::from_millis(end)),
                    ..options
                },
                duration
            )
            .is_err());
        }
        assert_eq!(range_duration(Options::default(), duration), Some(duration));
        assert!(validate_range(Options::default(), Duration::ZERO).is_ok());
    }

    #[test]
    fn suggested_name_keeps_unicode_within_the_filename_budget() {
        let source = PathBuf::from(format!("{}.mp4", "片段🙂".repeat(100)));
        let name = suggested_name(
            &source,
            Options {
                start: Duration::from_millis(1234),
                end: Some(Duration::from_millis(5678)),
                ..Options::default()
            },
        );
        assert!(name.encode_utf16().count() <= 255);
        assert!(name.ends_with("_1234-5678.gif"));
        assert!(name.starts_with("片段🙂"));
    }

    #[test]
    fn dropping_session_cancels_its_outstanding_job() {
        let cancel = Arc::new(AtomicBool::new(false));
        let session = GifSession {
            job: Some(GifJob {
                cancel: cancel.clone(),
                progress: Arc::new(AtomicU32::new(0)),
                generation: 1,
                source: PathBuf::from("video.mp4"),
                options: Options::default(),
                phase: Phase::Preparing,
                report_cancel: false,
            }),
            ..GifSession::default()
        };
        drop(session);
        assert!(cancel.load(Ordering::Acquire));
    }
}
