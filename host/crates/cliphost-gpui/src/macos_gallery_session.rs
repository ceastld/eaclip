//! The native gallery has one asynchronous command slot. Its result stays
//! reserved until the submitting panel consumes or abandons it, even after
//! AppKit finishes the operation and starts processing another window.
#[cfg(target_os = "macos")]
use super::{files, tr};
use std::cell::RefCell;

#[derive(Default)]
struct Slots {
    next: u64,
    mounted: usize,
    clipboard: Option<u64>,
    owner: Option<u64>,
}

impl Slots {
    fn attach(&mut self, clipboard: bool) -> u64 {
        self.next = self.next.wrapping_add(1);
        self.mounted += 1;
        if clipboard {
            self.clipboard = Some(self.next);
        }
        self.next
    }

    fn claim(&mut self, id: u64) -> bool {
        if self.owner.is_some() {
            return false;
        }
        self.owner = Some(id);
        true
    }

    fn release(&mut self, id: u64) -> bool {
        self.owner.take_if(|owner| *owner == id).is_some()
    }

    fn detach(&mut self, id: u64) -> Retire {
        self.mounted -= 1;
        if self.clipboard == Some(id) {
            self.clipboard = None;
        }
        let owned = self.release(id);
        if self.mounted == 0 {
            Retire::Catalog
        } else if owned {
            Retire::Command
        } else {
            Retire::None
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Retire {
    None,
    Command,
    Catalog,
}

// Only the GPUI main thread may hand off commands to AppKit. Decoder
// workers never hold a session or poll for a result.
thread_local! {
    static SLOTS: RefCell<Slots> = RefCell::default();
}

pub(super) struct Session(pub(super) u64);

impl Session {
    pub(super) fn new(clipboard: bool) -> Self {
        Self(SLOTS.with_borrow_mut(|slots| slots.attach(clipboard)))
    }

    #[cfg(target_os = "macos")]
    pub(super) fn submit(&self, start: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        if !SLOTS.with_borrow_mut(|slots| slots.claim(self.0)) {
            return Err(tr(
                "图库正在处理其他操作。",
                "Another gallery action is in progress.",
            )
            .into());
        }
        let result = start();
        if result.is_err() {
            SLOTS.with_borrow_mut(|slots| slots.release(self.0));
        }
        result
    }

    #[cfg(target_os = "macos")]
    pub(super) fn poll(&self) -> Option<Result<(), String>> {
        if !SLOTS.with_borrow(|slots| slots.owner == Some(self.0)) {
            // A dismissal may already have retired our slot before the
            // clipboard presentation or the GPUI view changed.
            return Some(Err(tr("操作已取消。", "Action cancelled.").into()));
        }
        let result = files::take_result()?;
        SLOTS.with_borrow_mut(|slots| slots.release(self.0));
        Some(result)
    }

    #[cfg(target_os = "macos")]
    pub(super) fn cancel(&self) {
        cancel(self.0);
    }
}

#[cfg(target_os = "macos")]
fn cancel(id: u64) {
    if SLOTS.with_borrow_mut(|slots| slots.release(id)) {
        files::cancel_command();
    }
}

#[cfg(target_os = "macos")]
pub(super) fn cancel_clipboard() {
    if let Some(id) = SLOTS.with_borrow(|slots| slots.clipboard) {
        cancel(id);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let retire = SLOTS.with_borrow_mut(|slots| slots.detach(self.0));
        #[cfg(target_os = "macos")]
        match retire {
            Retire::None => {}
            Retire::Command => files::cancel_command(),
            Retire::Catalog => files::cancel_pending(),
        }
        #[cfg(not(target_os = "macos"))]
        let _ = retire;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_embedded_gallery_only_the_issuing_window_can_collect_or_cancel() {
        let mut slots = Slots::default();
        let clipboard = slots.attach(true);
        let settings = slots.attach(false);
        assert!(slots.claim(settings));
        assert!(!slots.claim(clipboard));
        assert!(!slots.release(clipboard));
        assert_eq!(slots.detach(clipboard), Retire::None);
        let reopened = slots.attach(true);
        assert_eq!(slots.clipboard, Some(reopened));
        assert!(!slots.release(reopened));
        assert!(slots.release(settings));
        assert!(slots.claim(reopened));
        assert!(!slots.release(clipboard));
        assert_eq!(slots.detach(reopened), Retire::Command);
        assert!(slots.claim(settings));
        assert_eq!(slots.detach(settings), Retire::Catalog);
        assert_eq!(slots.owner, None);
        assert_eq!(slots.clipboard, None);
    }
}
