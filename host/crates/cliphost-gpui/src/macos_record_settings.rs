//! The settings page edits defaults only. Permissions, source, audio and
//! the destination remain explicit choices in the live recording panel.
use super::*;
use rustshot::macos_record::{
    recording_defaults, save_recording_defaults, RecordingDefaults, DELAY_CHOICES, FPS_CHOICES,
    GIF_COLOR_CHOICES, SHORT_SIDE_CHOICES,
};

#[derive(Clone, Copy)]
pub(super) enum Edit {
    Gif(bool),
    Fps(u32),
    Resolution(u32),
    Colors(u32),
    Delay(u32),
    Cursor(bool),
    Annotate(bool),
}

#[derive(Clone, Copy)]
pub(super) struct Draft {
    base: RecordingDefaults,
    values: RecordingDefaults,
}

impl Draft {
    fn new(base: RecordingDefaults) -> Self {
        Self { base, values: base }
    }

    pub(super) fn dirty(&self) -> bool {
        self.base != self.values
    }

    fn edit(&mut self, edit: Edit) -> bool {
        let v = &mut self.values;
        match edit {
            Edit::Gif(value) => v.gif = value,
            Edit::Fps(value) if !v.gif && FPS_CHOICES.contains(&value) => v.fps = value,
            Edit::Resolution(value) if !v.gif && SHORT_SIDE_CHOICES.contains(&value) => {
                v.short_side = value
            }
            Edit::Colors(value) if v.gif && GIF_COLOR_CHOICES.contains(&value) => {
                v.gif_colors = value
            }
            Edit::Delay(value) if DELAY_CHOICES.contains(&value) => v.delay = value,
            Edit::Cursor(value) => v.show_cursor = value,
            Edit::Annotate(value) => v.annotate = value,
            _ => return false,
        }
        true
    }
}

fn unavailable() -> String {
    tr("录屏设置不可用。", "Recording settings are unavailable.").into()
}

impl Page {
    pub(super) fn record_snapshot(&self) -> Result<Draft, String> {
        #[cfg(debug_assertions)]
        if self.isolated && cliphost_core::is_headless() {
            return Ok(Draft::new(self.record_fixture));
        }
        if !self.interactive() {
            return Err(unavailable());
        }
        recording_defaults().map(Draft::new)
    }

    pub(super) fn record_action(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.recording.as_mut() else {
            return;
        };
        match action {
            Action::Record(edit) => {
                if draft.edit(edit) {
                    self.message = None;
                    cx.notify();
                }
                return;
            }
            Action::Save if draft.dirty() => {}
            _ => return,
        }
        let Draft { base, values } = *draft;
        #[cfg(debug_assertions)]
        if self.isolated && cliphost_core::is_headless() {
            if self.record_fixture == base {
                self.record_fixture = values;
                self.reload(window, cx);
            } else {
                self.message = Some((true, "Fixture conflict".into()));
                cx.notify();
            }
            return;
        }
        if !self.interactive() {
            self.message = Some((true, unavailable()));
            cx.notify();
            return;
        }
        self.message = None;
        self.set_busy(true, cx);
        let (send, receive) = tokio::sync::oneshot::channel();
        cx.background_executor()
            .spawn(async move {
                let _ = send.send(save_recording_defaults(base, values));
            })
            .detach();
        self.await_save(receive, None, window, cx);
    }
}

impl Surface<'_> {
    fn record_row(&self, title: &'static str, control: Div) -> AnyElement {
        widgets::row(self.narrow, false, self.sizes)
            .child(widgets::label_column(self.narrow).child(self.label(title)))
            .child(control)
            .into_any_element()
    }

    pub(super) fn recording(&self, draft: Option<&Draft>, cx: &Context<Page>) -> Div {
        let Some(draft) = draft else {
            return widgets::page_column().child(widgets::note(
                tr("请检查配置后重新加载。仍可在开始录屏时选择本次参数。",
                   "Check your settings and reload. You can still choose options when starting a recording."),
                self.palette,
            ));
        };
        let v = draft.values;
        let values = |id: &'static str, choices: &[u32], current: u32, update: fn(u32) -> Edit| {
            widgets::segmented(self.palette).children(choices.iter().enumerate().map(
                |(index, &value)| {
                    let label = if id == "record-resolution" {
                        format!("{value}p")
                    } else if value == 0 {
                        tr("无", "Off").to_owned()
                    } else {
                        value.to_string()
                    };
                    self.choice(
                        (id, index),
                        label,
                        current == value,
                        Action::Record(update(value)),
                        cx,
                    )
                },
            ))
        };
        let format = widgets::segmented(self.palette)
            .child(self.choice(
                "record-mp4",
                "MP4",
                !v.gif,
                Action::Record(Edit::Gif(false)),
                cx,
            ))
            .child(self.choice(
                "record-gif",
                "GIF",
                v.gif,
                Action::Record(Edit::Gif(true)),
                cx,
            ));
        let mut rows = vec![self.record_row(tr("默认格式", "Default format"), format)];
        let note = if v.gif {
            rows.push(self.record_row(
                tr("GIF 色数", "GIF colors"),
                values(
                    "record-colors",
                    &GIF_COLOR_CHOICES,
                    v.gif_colors,
                    Edit::Colors,
                ),
            ));
            tr(
                "GIF 为静音动图，每秒 10 帧，长边最多 960 像素，最长录制 30 秒。",
                "Silent GIFs use 10 fps, up to 960 px on the longer side and up to 30 seconds.",
            )
        } else {
            rows.push(self.record_row(
                tr("帧率 (fps)", "Frame rate (fps)"),
                values("record-fps", &FPS_CHOICES, v.fps, Edit::Fps),
            ));
            rows.push(self.record_row(
                tr("分辨率上限", "Resolution limit"),
                values(
                    "record-resolution",
                    &SHORT_SIDE_CHOICES,
                    v.short_side,
                    Edit::Resolution,
                ),
            ));
            tr("画面按比例缩放。系统声音和麦克风需在每次录制时选择。",
               "Video keeps its aspect ratio. Choose system audio and microphone for each recording.")
        };
        let delay = self.record_row(
            tr("倒计时（秒）", "Countdown (seconds)"),
            values("record-delay", &DELAY_CHOICES, v.delay, Edit::Delay),
        );
        let switch = |id, title, on, edit| {
            widgets::row(false, false, self.sizes)
                .child(widgets::label_column(false).child(self.label(title)))
                .child(self.toggle(id, title, on, Action::Record(edit), cx))
                .into_any_element()
        };
        widgets::page_column()
            .child(self.group(tr("录屏输出", "Recording output"), rows)
                .child(widgets::note(note, self.palette)))
            .child(self.group(tr("录制选项", "Recording options"), [
                delay,
                switch("record-cursor", tr("显示鼠标指针", "Show cursor"), v.show_cursor, Edit::Cursor(!v.show_cursor)),
                switch("record-annotate", tr("实时标注", "Live annotation"), v.annotate, Edit::Annotate(!v.annotate)),
            ]).child(widgets::note(tr(
                "下次打开录屏窗口时生效。临时调整只影响当次录制。",
                "Applies the next time you open the recorder. Changes there apply to that recording only.",
            ), self.palette)))
    }
}

#[cfg(debug_assertions)]
impl Page {
    pub(in crate::settings) fn verify_recording(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        assert!(self.isolated && cliphost_core::is_headless() && self.can_leave(cx));
        assert!(self.tab == Some(Tab::Record) && self.base.is_none() && !self.slider_enabled());
        let original = self.record_fixture;
        let output = self.fixture.clone();
        let tokens = self.tokens.clone().unwrap();
        let dark = self.dark;
        for edit in [
            Edit::Fps(60),
            Edit::Resolution(1080),
            Edit::Delay(3),
            Edit::Cursor(false),
            Edit::Annotate(true),
            Edit::Gif(true),
            Edit::Colors(64),
            Edit::Fps(24),
        ] {
            self.dispatch(Action::Record(edit), window, cx);
        }
        let pending = self.recording.unwrap().values;
        assert_eq!(
            (
                pending.fps,
                pending.short_side,
                pending.delay,
                pending.gif_colors
            ),
            (60, 1080, 3, 64)
        );
        assert!(pending.gif && pending.annotate && !pending.show_cursor && !self.can_leave(cx));
        self.show("shot-save", tokens.clone(), dark, window, cx);
        assert!(self.tab == Some(Tab::Record));
        self.record_fixture.delay = 5;
        self.dispatch(Action::Save, window, cx);
        assert!(
            matches!(self.message, Some((true, _))) && self.recording.unwrap().values == pending
        );
        self.dispatch(Action::Reload, window, cx);
        assert!(self.can_leave(cx) && self.recording.unwrap().values.delay == 5);
        self.dispatch(Action::Record(Edit::Fps(24)), window, cx);
        self.dispatch(Action::Save, window, cx);
        self.show("shot-capture", tokens.clone(), dark, window, cx);
        assert!(self.recording.is_none() && self.base == output);
        self.show("shot-record", tokens, dark, window, cx);
        assert_eq!(self.recording.unwrap().values.fps, 24);
        self.record_fixture = original;
        self.reload(window, cx);
        assert!(self.can_leave(cx) && self.fixture == output);
        println!("Recording defaults checked format-specific fields, conflicts, cancellation and reopening.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_workspace_recording_preserves_inactive_choices_and_rejects_stale_edits() {
        let mut draft = Draft::new(RecordingDefaults::default());
        assert!(!draft.edit(Edit::Colors(64)));
        assert!(!draft.edit(Edit::Resolution(0)));
        assert!(!draft.edit(Edit::Delay(99)));
        assert!(!draft.edit(Edit::Fps(0)));
        assert!(!draft.dirty());
        assert!(draft.edit(Edit::Fps(60)));
        assert!(draft.edit(Edit::Resolution(720)));
        assert!(draft.edit(Edit::Gif(true)));
        assert!(!draft.edit(Edit::Fps(30)));
        assert!(!draft.edit(Edit::Resolution(2160)));
        assert!(draft.edit(Edit::Colors(128)));
        assert!(draft.edit(Edit::Gif(false)));
        assert_eq!(
            (
                draft.values.fps,
                draft.values.short_side,
                draft.values.gif_colors
            ),
            (60, 720, 128)
        );
    }
}
