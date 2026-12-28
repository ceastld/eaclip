//! 普通桌面截图的选区草稿。只有闭合成功后才改 Editor，取消可回到原有矩形和标注。
use super::{show_screenshot_toolbar, Action, CaptureView};
pub(crate) use crate::shape_draft::{Draft, Mode};
use crate::{annotation::Point, geometry::Rect, gpui_capture::hwnd, Result};
use gpui::{Context, KeyDownEvent, MouseDownEvent, MouseUpEvent, Window};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, SetCapture};

#[path = "capture_shape_bar.rs"]
mod bar;
#[path = "capture_shape_paint.rs"]
mod paint;

#[cfg(test)]
#[path = "capture_shapes_tests.rs"]
mod tests;

pub(super) fn switch_key(event: &KeyDownEvent) -> bool {
    let m = event.keystroke.modifiers;
    event.keystroke.key == "tab" && m.control && !m.alt && !m.platform && !m.function
}

#[derive(Clone, Copy)]
enum Command {
    Switch(Option<Mode>),
    Subtract(bool),
    Undo,
    MoveBar,
    Finish,
    Copy,
    Save,
}

impl CaptureView {
    pub(crate) fn shape_host(&self) -> bool {
        #[cfg(feature = "embedded-host")]
        if crate::embedded::record_intent_pending() {
            return false;
        }
        !self.pin_mode
            && self.image_canvas.is_none()
            && !crate::capture_copy_cli::active()
            && !crate::capture_result_cli::active()
            && self.quick_action.recipe.is_none_or(|recipe| {
                recipe.edit && recipe.source == crate::quick_action::Source::Region
            })
    }

    pub(crate) fn can_start_shapes(&self) -> bool {
        self.shape_host()
            && self.frozen_capture_idle()
            && !self.screenshot_toolbar_menu_busy()
            && self.screenshot_toolbar_menu.presentation().is_none()
            && !self.smart_mode()
            && !self
                .capture_lock
                .as_ref()
                .is_some_and(|lock| lock.is_cancelled())
    }

    pub(crate) fn start_shapes(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if self.can_start_shapes() {
            self.shape_command(Command::Switch(Some(mode)), window, cx);
        }
    }

    fn switch_shape(&mut self, mode: Option<Mode>, window: &mut Window) -> Result<()> {
        if self.shapes.as_ref().map(|draft| draft.mode) == mode {
            return Ok(());
        }
        let draft = mode
            .map(|mode| Draft::new(mode, self.editor.crop))
            .transpose()?;
        self.invalidate_click_sequence();
        self.clear_pointer_tracking();
        self.wheel_input.reset();
        self.flyout.close();
        self.stop_capture_color();
        self.set_manual_preview(None);
        self.suspend_control_tracking();
        self.painted_preview.set(None);
        self.painted_selection.set(None);
        self.shapes = draft;
        window.focus(&self.focus);
        Ok(())
    }

    pub(super) fn shape_pointer(&mut self, pos: gpui::Point<gpui::Pixels>, window: &Window) {
        let p = self.physical(pos, window);
        let canvas = self.source.full();
        self.pointer = (
            p.0.clamp(0, canvas.width as i32),
            p.1.clamp(0, canvas.height as i32),
        );
        self.pointer_sample = Point {
            x: self.pointer.0 as f32,
            y: self.pointer.1 as f32,
        };
    }

    pub(super) fn shape_down(
        &mut self,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        if self.saving {
            return;
        }
        self.shape_pointer(e.position, window);
        self.status.clear();
        let draft = self.shapes.as_mut().unwrap();
        match draft.mode {
            Mode::Polygon => {
                if draft.vertex(
                    self.pointer_sample,
                    e.click_count == 2,
                    window.scale_factor(),
                ) {
                    self.shape_command(Command::Finish, window, cx);
                }
            }
            Mode::Regions => {
                draft.drag_add = !(draft.subtract || e.modifiers.alt);
                self.pointer_down_start = Some(self.pointer);
                unsafe {
                    SetCapture(hwnd(window));
                }
            }
        }
        cx.notify();
    }

    fn end_region_drag(&mut self, window: &Window) -> Option<(i32, i32)> {
        let start = self.pointer_down_start.take()?;
        if unsafe { GetCapture() } == hwnd(window) {
            self.release_capture();
        }
        Some(start)
    }

    pub(super) fn shape_up(
        &mut self,
        e: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        let Some(start) = self.end_region_drag(window) else {
            return;
        };
        self.shape_pointer(e.position, window);
        let bounds = self.source.full();
        let rect = Rect::drag(start, self.pointer, bounds.width, bounds.height);
        let draft = self.shapes.as_mut().unwrap();
        if let Err(error) = draft.region(rect, draft.drag_add) {
            self.status = error.to_string();
        }
        cx.notify();
    }

    pub(crate) fn shape_right(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let finish = self.shapes.as_ref().is_some_and(Draft::ready);
        let command = if finish {
            Command::Finish
        } else {
            Command::Switch(None)
        };
        self.shape_command(command, window, cx);
    }

    pub(super) fn shape_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        if event.is_held {
            return;
        }
        let m = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        let mode = self.shapes.as_ref().unwrap().mode;
        let command = if switch_key(event) {
            Command::Switch(match (mode, m.shift) {
                (Mode::Polygon, false) => Some(Mode::Regions),
                (Mode::Regions, true) => Some(Mode::Polygon),
                _ => None,
            })
        } else if m.alt || m.platform || m.function || m.shift {
            return;
        } else {
            match (key, m.control) {
                ("escape", false) => Command::Switch(None),
                ("enter", false) => Command::Finish,
                ("space", false) => Command::MoveBar,
                ("backspace", false) | ("z", true) => Command::Undo,
                ("c", true) => Command::Copy,
                ("s", true) => Command::Save,
                _ => return,
            }
        };
        self.shape_command(command, window, cx);
    }

    fn shape_command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        cx.notify();
        if self.pointer_down_start.is_some() {
            if matches!(command, Command::Switch(None) | Command::Undo) {
                self.end_region_drag(window);
            }
            return;
        }
        self.status.clear();
        let result = match (command, &mut self.shapes) {
            (Command::Switch(mode), _) => self.switch_shape(mode, window),
            (_, None) => return,
            (Command::Subtract(subtract), Some(draft)) => {
                draft.subtract = subtract;
                return;
            }
            (Command::Undo, Some(draft)) => return draft.undo(),
            (Command::MoveBar, Some(draft)) => {
                draft.bar_top = !draft.bar_top;
                return;
            }
            _ => self.finish_shape(command, window, cx),
        };
        if let Err(error) = result {
            self.status = error.to_string();
        }
    }

    fn finish_shape(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let draft = self.shapes.as_ref().unwrap();
        if draft.mode == Mode::Polygon {
            let (crop, mask) = draft.polygon(self.source.full())?;
            self.switch_shape(None, window)?;
            self.editor.set_crop(Some(crop));
            self.editor.document.set_crop_mask(Some(mask));
            self.toolbar_monitor = self.crop_anchor_monitor(Some(crop), self.pointer);
            show_screenshot_toolbar(&mut self.toolbar_visibility, &self.editor);
            match command {
                Command::Copy => self.perform(Action::Copy, window, cx),
                Command::Save => self.perform(Action::Save, window, cx),
                _ => {}
            }
            return Ok(());
        }
        if !draft.ready() {
            return Err(tr!("请先拖出要保留的区域", "Drag to select an area first").into());
        }
        // 先按原屏幕坐标合成标注和指针，再平移选中像素。多孔成品没有唯一桌面原点。
        let plan = draft.plan.clone();
        let image = plan.render(|rect| self.content_image_in(rect))?;
        match command {
            Command::Copy => self.copy_image_result(Ok(image), None, window),
            Command::Save => self.save_image(image.into(), window, cx),
            _ => {
                crate::image_editor::open(image, None, cx)?;
                self.flush_tool_presets();
                self.capture_lock.take();
                window.remove_window();
            }
        }
        Ok(())
    }
}
