//! A file row stays clickable until a left-button gesture crosses the drag threshold.
//! File checks run on the preparation worker. Only the HWND thread enters OLE.
use super::*;
use crate::drag_drop::{DragOutDispatcher, DropTicket};
use gpui::Point;
use std::sync::{atomic::AtomicBool, mpsc};
use windows::Win32::{
    Foundation::HWND,
    Graphics::Gdi::{CreateRectRgn, DeleteObject, SetWindowRgn},
    System::Threading::GetCurrentThreadId,
    UI::WindowsAndMessaging::GetWindowThreadProcessId,
};

pub(super) fn file_id(node: &Value) -> Option<&str> {
    if enabled(node)
        && !expandable(node)
        && node["role"] == "file"
        && node["kind"] == "Command"
        && node["payload"]["isDirectory"] == false
    {
        node["id"].as_str()
    } else {
        None
    }
}

struct Press {
    row: hint::Row,
    id: String,
    start: Point<Pixels>,
}

impl Press {
    fn crossed(&self, position: Point<Pixels>) -> bool {
        let delta = position - self.start;
        f32::from(delta.x).hypot(f32::from(delta.y)) >= 5.
    }

    fn current(&self, columns: &[Column]) -> bool {
        columns.get(self.row.index).is_some_and(|col| {
            col.entry == self.row.entry
                && col.pending.is_none()
                && col.items.get(self.row.row).and_then(file_id) == Some(self.id.as_str())
        })
    }
}

struct Pending {
    dispatcher: DragOutDispatcher,
    ticket: DropTicket,
    entered: Arc<AtomicBool>,
    reply: mpsc::Receiver<Result<Value, String>>,
}

#[derive(Default)]
pub(super) struct FileDrag {
    press: Option<Press>,
    // Even a rejected or cancelled drag must not turn into a Shell open on mouse-up.
    pub(super) consumed: bool,
    pending: Option<Pending>,
}

impl FileDrag {
    pub(super) fn tracking(&self) -> bool {
        self.press.is_some() || self.pending.is_some()
    }

    pub(super) fn pointer_down(&mut self, button: MouseButton) {
        self.press = None;
        if button == MouseButton::Left {
            self.consumed = self.pending.is_some();
        }
    }

    fn take_drag(&mut self, position: Point<Pixels>) -> Option<Press> {
        if self.press.as_ref()?.crossed(position) {
            self.consumed = true;
            self.press.take()
        } else {
            None
        }
    }

    pub(super) fn release(&mut self, position: Point<Pixels>) {
        // A coalesced final move may arrive as mouse-up only.
        self.consumed |= self
            .press
            .take()
            .is_some_and(|press| press.crossed(position));
        if let Some(pending) = &self.pending {
            // A slow filesystem probe cannot borrow a later click. Once in DoDragDrop,
            // however, the mouse-up belongs to the destination.
            if !pending.entered.load(Ordering::Acquire) {
                pending.dispatcher.cancel();
            }
        }
    }
}

// The transparent Super menu covers the entire work area. Remove its hit region
// while OLE finds the real drop target. Hiding the HWND would retire the dispatcher.
struct EmptyRegion(HWND);
impl EmptyRegion {
    fn install(hwnd: HWND) -> Result<Self, String> {
        let region = unsafe { CreateRectRgn(0, 0, 0, 0) };
        if !region.is_invalid() {
            if unsafe { SetWindowRgn(hwnd, Some(region), true) } != 0 {
                return Ok(Self(hwnd));
            }
            unsafe {
                let _ = DeleteObject(region.into());
            }
        }
        Err(tr("无法开始拖动文件。", "Could not start the file drag.").into())
    }
}
impl Drop for EmptyRegion {
    fn drop(&mut self) {
        // The menu normally has no window region. It can also be destroyed
        // during the native modal loop.
        unsafe {
            if GetWindowThreadProcessId(self.0, None) == GetCurrentThreadId() {
                SetWindowRgn(self.0, None, false);
            }
        }
    }
}

impl SuperMenuWindow {
    pub(super) fn arm_file_drag(&mut self, row: hint::Row, id: &str, start: Point<Pixels>) {
        if !self.busy
            && !self.settings_open
            && !self.dirs_open
            && !self.browsing()
            && self.value_drag.is_none()
            && !self.file_drag.tracking()
        {
            self.file_drag.press = Some(Press {
                row,
                id: id.to_owned(),
                start,
            });
        }
    }

    pub(super) fn move_file_drag(
        &mut self,
        event: &gpui::MouseMoveEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.file_drag.press.is_none() {
            return self.file_drag.pending.is_some();
        }
        if event.pressed_button != Some(MouseButton::Left) {
            self.file_drag.release(event.position);
            return false;
        }
        let Some(press) = self.file_drag.take_drag(event.position) else {
            return true;
        };
        if self.busy || !press.current(&self.columns) {
            return true;
        }
        self.cascade.cancel();
        self.hints.cancel(cx);
        self.cancel_file_preview();
        match self.start_file_drag(press.id) {
            Ok(pending) => {
                self.file_drag.pending = Some(pending);
                self.busy = true;
            }
            Err(error) => self.status = error,
        }
        cx.notify();
        true
    }

    fn start_file_drag(&self, id: String) -> Result<Pending, String> {
        let key = self.session.clone().ok_or("Menu session has ended.")?;
        let current = key.clone();
        let host = self.host.clone();
        let entered = Arc::new(AtomicBool::new(false));
        let started = entered.clone();
        let dispatcher = DragOutDispatcher::attach(
            self.source_hwnd as isize,
            Arc::new(move |payload, ticket| {
                let host = host.clone();
                let current = current.clone();
                let hwnd = HWND(ticket.hwnd() as *mut _);
                let guard = Arc::new(move || {
                    ticket.verify()?;
                    if !current.is_current(&host) {
                        return Err("Menu session has ended.".to_owned());
                    }
                    Ok(())
                });
                guard()?;
                started.store(true, Ordering::Release);
                let _overlay = EmptyRegion::install(hwnd)?;
                cliphost_core::ole_drag::begin_ole_drag_guarded(payload, guard)
            }),
        )?;
        dispatcher.sync_session(self.value_presentation, true);
        let bound = dispatcher.bound_host(&self.host);
        let (ticket, reply) = dispatcher
            .start_ticketed(move || bound.super_menu_drag_file(&key.id, key.generation, &id))?;
        Ok(Pending {
            dispatcher,
            ticket,
            entered,
            reply,
        })
    }

    pub(super) fn poll_file_drag(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(pending) = &self.file_drag.pending else {
            return false;
        };
        let result = match pending.reply.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return true,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(tr("文件拖动已中断。", "File drag interrupted.").into())
            }
        };
        if self.session.as_ref().is_some_and(|key| self.current(key)) {
            if let Err(error) = result {
                if pending.ticket.is_current() {
                    self.host.show_host_toast(&error, "error", None, None, None);
                }
            }
            self.dismiss_now(cx);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn armed() -> FileDrag {
        FileDrag {
            press: Some(Press {
                row: hint::Row {
                    index: 0,
                    row: 0,
                    entry: 10,
                },
                id: "item".into(),
                start: gpui::point(px(10.), px(10.)),
            }),
            ..Default::default()
        }
    }

    #[test]
    fn file_drag_once_past_threshold_never_invokes_on_release() {
        let mut gesture = armed();
        let near = gpui::point(px(12.), px(13.));
        let far = gpui::point(px(13.), px(14.));
        assert!(gesture.take_drag(near).is_none());
        gesture.release(near);
        assert!(!gesture.consumed && !gesture.tracking());
        let mut gesture = armed();
        assert_eq!(gesture.take_drag(far).unwrap().id, "item");
        assert!(gesture.take_drag(far).is_none());
        gesture.release(near);
        assert!(gesture.consumed);
        gesture.pointer_down(MouseButton::Left);
        assert!(!gesture.consumed);
        let mut coalesced = armed();
        coalesced.release(far);
        assert!(coalesced.consumed && !coalesced.tracking());
    }

    #[test]
    fn file_drag_stays_with_the_original_file_row() {
        let file = json!({"id":"item", "role":"file", "kind":"Command", "isEnabled":true,
            "payload":{"path":"C:/fixture/测试.txt", "isDirectory":false}});
        let mut column =
            Column::from_page("recent".into(), "children", 0., &json!({"items":[file]}));
        column.entry = 10;
        let press = armed().press.unwrap();
        assert!(press.current(std::slice::from_ref(&column)));
        column.entry += 1;
        assert!(!press.current(&[column]));
        for (field, value) in [
            ("id", json!("different")),
            ("role", json!("recent-files")),
            ("kind", json!("Folder")),
            ("isEnabled", json!(false)),
            ("payload", json!({"isDirectory":true})),
            ("payload", json!({"path":"shell:::this-pc"})),
        ] {
            let mut changed = file.clone();
            changed[field] = value;
            let mut col =
                Column::from_page("recent".into(), "children", 0., &json!({"items":[changed]}));
            col.entry = 10;
            assert!(!press.current(&[col]), "{field}");
        }
    }
}
