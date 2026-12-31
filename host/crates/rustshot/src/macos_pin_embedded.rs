//! Snapshot of the in-process AppKit pin shelf. All public functions run on
//! the main thread. Listing never opens a window, reads files or restores pins.
use std::{
    ffi::c_void,
    panic::{catch_unwind, AssertUnwindSafe},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Text,
    Image,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Action {
    Locate = 1,
    Duplicate = 2,
    Restore = 3,
    Copy = 4,
}

/// The public fields are for presentation. Only list() issues entries. Editing
/// a field or copying a new key onto a retired entry cannot redirect an action.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Entry {
    pub key: String,
    pub name: String,
    pub kind: Kind,
    pub added: i64,
    pub closed: bool,
    issued: Issued,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Issued {
    token: [u8; 16],
    added: i64,
    closed: bool,
    image: bool,
    width: u32,
    height: u32,
}

impl Issued {
    fn entry(self) -> Entry {
        let (kind, name) = if self.image {
            let title = tr!("图片贴图", "Image pin");
            let name = if self.width > 0 && self.height > 0 {
                format!("{title} · {} × {}", self.width, self.height)
            } else {
                title.to_owned()
            };
            (Kind::Image, name)
        } else {
            (Kind::Text, tr!("文字贴图", "Text pin").to_owned())
        };
        Entry {
            key: format!("{:032x}", u128::from_be_bytes(self.token)),
            name,
            kind,
            added: self.added,
            closed: self.closed,
            issued: self,
        }
    }
}

impl Entry {
    fn verified(&self) -> bool {
        self == &self.issued.entry()
    }

    fn allows(&self, action: Action) -> bool {
        self.closed == (action == Action::Restore) && self.verified()
    }
}

type Visit = extern "C" fn(*mut c_void, *const u8, i64, bool, bool, u32, u32);
type Reply = extern "C" fn(*mut c_void, *const u8, usize);

unsafe extern "C" {
    fn rustshot_embedded_pins(context: *mut c_void, visit: Visit) -> bool;
    fn rustshot_embedded_pins_revision() -> u64;
    fn rustshot_embedded_pin_perform(token: *const u8, action: u32) -> i32;
    fn rustshot_embedded_pin_thumbnail(
        token: *const u8,
        context: *mut c_void,
        reply: Reply,
    ) -> bool;
}

/// Newest open pins first, followed by newest restorable closed pins.
/// No text body, undo stack, desktop pixels or editor draft enters this list.
pub fn list() -> Vec<Entry> {
    extern "C" fn visit(
        context: *mut c_void,
        token: *const u8,
        added: i64,
        closed: bool,
        image: bool,
        width: u32,
        height: u32,
    ) {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: the synchronous visitor lends exactly 16 UUID bytes.
            // The stack-owned vector is only accessed by this visitor.
            let items = unsafe { &mut *context.cast::<Vec<Entry>>() };
            let token = unsafe { *token.cast::<[u8; 16]>() };
            items.push(
                Issued {
                    token,
                    added,
                    closed,
                    image,
                    width,
                    height,
                }
                .entry(),
            );
        }));
    }
    let mut items = Vec::new();
    if unsafe { rustshot_embedded_pins(std::ptr::from_mut(&mut items).cast(), visit) } {
        items
    } else {
        Vec::new()
    }
}

/// Compare revisions for equality only. No image access or encoding occurs.
pub fn revision() -> u64 {
    unsafe { rustshot_embedded_pins_revision() }
}

fn thumb_bytes(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() < 24 || bytes.get(..8)? != b"\x89PNG\r\n\x1a\n" || bytes.get(12..16)? != b"IHDR"
    {
        return None;
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    ((1..=240).contains(&width) && (1..=240).contains(&height)).then(|| bytes.to_vec())
}

/// Complete once on the main thread. The worker sees only the frozen, flattened
/// image. A change of identity or protection while it runs discards the result.
pub fn thumbnail(entry: &Entry, reply: impl FnOnce(Option<Vec<u8>>) + 'static) {
    type Callback = Box<dyn FnOnce(Option<Vec<u8>>)>;
    extern "C" fn done(context: *mut c_void, bytes: *const u8, len: usize) {
        // SAFETY: native code owns this allocation only after accepting the
        // request. It replies exactly once, lending any bytes until return.
        let callback = unsafe { Box::from_raw(context.cast::<Callback>()) };
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let png = if bytes.is_null() || !(24..=512 * 1024).contains(&len) {
                None
            } else {
                thumb_bytes(unsafe { std::slice::from_raw_parts(bytes, len) })
            };
            callback(png);
        }));
    }

    let token = if entry.kind == Kind::Image && entry.verified() {
        entry.issued.token.as_ptr()
    } else {
        std::ptr::null()
    };
    let context = Box::into_raw(Box::new(Box::new(reply) as Callback)).cast();
    // The callback need not be Send. Native code only reads and invokes it on
    // the submitting main thread. A rejected request never stores the pointer.
    if !unsafe { rustshot_embedded_pin_thumbnail(token, context, done) } {
        done(context, std::ptr::null(), 0);
    }
}

/// Closed entries support Restore only. A successful restore consumes the
/// closed entry. The newly created window has a different identity.
pub fn perform(entry: &Entry, action: Action) -> Result<(), String> {
    let status = if entry.allows(action) {
        unsafe { rustshot_embedded_pin_perform(entry.issued.token.as_ptr(), action as u32) }
    } else {
        2
    };
    Err(match status {
        0 => return Ok(()),
        4 => tr!(
            "贴图正在处理或已达数量或内存上限，稍后重试。",
            "Pins are busy or at the count or memory limit. Try again later."
        ),
        5 => tr!(
            "剪贴板已经变化或不可用，请重试。",
            "Clipboard changed or unavailable. Try again."
        ),
        6 => tr!(
            "当前屏幕无法定位贴图。",
            "The pin is outside the current display."
        ),
        _ => tr!(
            "贴图已变化或当前操作不可用，请重新选择。",
            "The pin changed or this action is unavailable. Select it again."
        ),
    }
    .to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_embedded_pin_entries_reject_retargeting_and_cross_state_commands() {
        fn transferable<T: Send + Clone + Eq + std::fmt::Debug>() {}
        transferable::<Entry>();
        let record = Issued {
            token: [0x12; 16],
            added: 42,
            closed: false,
            image: true,
            width: 500,
            height: 230,
        };
        let open = record.entry();
        let closed = Issued {
            token: [0x23; 16],
            closed: true,
            ..record
        }
        .entry();
        assert_eq!(open.key.len(), 32);
        assert_ne!(open.key, closed.key);
        assert!(open.name.contains("500 × 230"));
        for action in [
            Action::Copy,
            Action::Locate,
            Action::Duplicate,
            Action::Restore,
        ] {
            assert_eq!(open.allows(action), action != Action::Restore);
            assert_eq!(closed.allows(action), action == Action::Restore);
        }
        let mut altered = open.clone();
        altered.key = closed.key;
        assert!(!altered.verified());
        let mut altered = open.clone();
        altered.name.push('!');
        assert!(!altered.verified());
        let mut altered = open.clone();
        altered.kind = Kind::Text;
        assert!(!altered.verified());
        let mut altered = open.clone();
        altered.closed = true;
        assert!(!altered.allows(Action::Restore));
        let mut altered = open;
        altered.added += 1;
        assert!(!altered.verified());
    }

    #[test]
    fn macos_embedded_pin_thumbnail_rejects_invalid_dimensions() {
        let mut header = *b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\xf0\0\0\0\x01";
        assert_eq!(thumb_bytes(&header).as_deref(), Some(&header[..]));
        header[19] = 241;
        assert!(thumb_bytes(&header).is_none());
        header[19] = 0;
        assert!(thumb_bytes(&header).is_none());
        assert!(thumb_bytes(&header[..20]).is_none());
    }
}
