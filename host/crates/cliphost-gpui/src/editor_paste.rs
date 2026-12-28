//! AppKit only lends these buffers for a synchronous user-initiated paste.
//! Never retain partial data after an exception, denial or pasteboard change.

const LIMIT: usize = 4 * 1024 * 1024;
const PLAIN: u8 = 0;
const HTML: u8 = 1;
const RTF: u8 = 2;

#[derive(Default)]
pub(super) struct Snapshot {
    pub(super) text: Option<String>,
    pub(super) html: Option<String>,
    rtf: Option<Vec<u8>>,
}

impl Snapshot {
    fn receive(&mut self, format: u8, data: &[u8]) -> bool {
        if data.is_empty() || data.len() > LIMIT {
            return false;
        }
        let slot = match format {
            PLAIN => &mut self.text,
            HTML if self.rtf.is_none() => &mut self.html,
            RTF if self.html.is_none() && self.rtf.is_none() => {
                self.rtf = Some(data.to_vec());
                return true;
            }
            _ => return false,
        };
        let Ok(value) = std::str::from_utf8(data) else {
            return false;
        };
        if slot.is_some() || data.contains(&0) {
            return false;
        }
        *slot = Some(value.strip_prefix('\u{feff}').unwrap_or(value).to_owned());
        true
    }

    fn finish(self, current: bool) -> Option<Self> {
        (current && (self.text.is_some() || self.html.is_some() || self.rtf.is_some()))
            .then_some(self)
    }

    // Only project complete snapshots after AppKit confirmed that the
    // pasteboard revision did not change. Prefer the original text flavor.
    #[cfg(target_os = "macos")]
    pub(super) fn project(mut self) -> Self {
        if let Some(raw) = self.rtf.take() {
            if let Some((text, html)) = cliphost_core::clipboard::macos_editor_rtf(&raw) {
                self.text.get_or_insert(text);
                if html.len() <= LIMIT {
                    self.html = Some(html);
                }
            }
        }
        if self.text.is_none() {
            self.text = self
                .html
                .as_deref()
                .and_then(cliphost_core::clipboard::macos_editor_html_text);
        }
        self
    }
}

#[cfg(target_os = "macos")]
pub(super) fn interactive() -> bool {
    !cfg!(test)
        && !cliphost_core::NATIVE_ACCEPTANCE_BUILD
        && !cliphost_core::is_headless()
        && std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() != Ok("1")
}

#[cfg(target_os = "macos")]
pub(super) fn read(html: bool) -> Option<Snapshot> {
    use std::ffi::c_void;
    type Sink = unsafe extern "C" fn(*mut c_void, u8, *const u8, usize) -> bool;
    unsafe extern "C" {
        fn eaclip_editor_read_paste(html: bool, context: *mut c_void, sink: Sink) -> bool;
    }
    unsafe extern "C" fn receive(
        context: *mut c_void,
        format: u8,
        data: *const u8,
        len: usize,
    ) -> bool {
        if context.is_null() || data.is_null() || len > LIMIT {
            return false;
        }
        // The caller owns both the snapshot and the NSData until we return.
        let snapshot = unsafe { &mut *context.cast::<Snapshot>() };
        snapshot.receive(format, unsafe { std::slice::from_raw_parts(data, len) })
    }
    if !interactive() {
        return None;
    }
    let mut snapshot = Snapshot::default();
    let context = std::ptr::from_mut(&mut snapshot).cast();
    let current = unsafe { eaclip_editor_read_paste(html, context, receive) };
    snapshot.finish(current)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::rich_editor::{clipboard_paste_plan, ClipboardPaste, RichEditorKind};

    #[test]
    fn macos_editor_paste_uses_one_snapshot_for_html_and_plain_text() {
        let mut data = Snapshot::default();
        assert!(data.receive(PLAIN, "我的文字 🦀".as_bytes()));
        assert!(data.receive(HTML, "\u{feff}<b>正文</b>".as_bytes()));
        assert!(!data.receive(RTF, b"second rich flavor"));
        let data = data.finish(true).unwrap();
        let plan = |kind| {
            clipboard_paste_plan(
                kind,
                false,
                false,
                data.html.as_deref(),
                data.text.as_deref(),
            )
            .unwrap()
            .unwrap()
        };
        assert!(
            matches!(plan(RichEditorKind::Html), ClipboardPaste::Html(value) if value.text == "正文")
        );
        assert!(
            matches!(plan(RichEditorKind::Im), ClipboardPaste::Text(value) if value == "我的文字 🦀")
        );
    }

    #[test]
    fn macos_editor_paste_discards_invalid_or_replaced_data() {
        assert!(Snapshot::default().finish(true).is_none());
        let mut data = Snapshot::default();
        assert!(!data.receive(HTML, &[0xff]));
        assert!(!data.receive(PLAIN, b"a\0b"));
        assert!(!data.receive(PLAIN, &vec![b'x'; LIMIT + 1]));
        assert!(!data.receive(99, b"unknown"));
        assert!(data.receive(PLAIN, b"first"));
        assert!(!data.receive(PLAIN, b"second"));
        assert!(data.receive(RTF, b"first"));
        assert!(!data.receive(RTF, b"second"));
        assert!(data.finish(false).is_none());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_editor_paste_projects_rtf_without_attachments_or_hidden_text() {
        let rtf = br"{\rtf1\ansi{\b \u20013?\u25991?}{\v secret}{\object hidden}}";
        let mut data = Snapshot::default();
        assert!(data.receive(RTF, rtf));
        let paste = data.finish(true).unwrap().project();
        assert_eq!(paste.text.as_deref(), Some("中文"));
        let html = paste.html.unwrap();
        assert!(html.contains("<b>中文</b>"));
        assert!(!html.contains("hidden") && !html.contains("secret"));
        let mut data = Snapshot::default();
        assert!(data.receive(PLAIN, b"original"));
        assert!(data.receive(RTF, b"broken"));
        let paste = data.finish(true).unwrap().project();
        assert_eq!(paste.text.as_deref(), Some("original"));
        assert!(paste.html.is_none());
        let mut data = Snapshot::default();
        assert!(data.receive(HTML, "<b>中文</b>".as_bytes()));
        assert_eq!(
            data.finish(true).unwrap().project().text.as_deref(),
            Some("中文")
        );
    }
}
