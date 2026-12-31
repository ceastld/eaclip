//! Workspace bridge to the editor's existing, serialized Save & Output store.
use super::{copy_bytes, ByteSink};
use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    ptr,
};

/// Clone a snapshot to edit its non-folder fields. Folder changes are separate
/// immediate operations. A hidden or redundant recent folder is omitted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveProfile {
    pub directory: String,
    pub recent: Option<String>,
    pub pattern: String,
    pub jpeg: bool,
    pub quality: u8,
    pub history: bool,
    /// 0 copy, 1 copy and save, 2 save, 3 pin, 4 copy and pin.
    pub finish: u8,
    revision: u64,
}

#[repr(C)]
#[derive(Default)]
struct Values {
    revision: u64,
    quality: u8,
    finish: u8,
    jpeg: bool,
    history: bool,
}

type Reply = Box<dyn FnOnce(Result<(), String>) + Send>;
type Completion = extern "C" fn(u64, i32);

unsafe extern "C" {
    fn rustshot_save_profile_get(
        values: *mut Values,
        folder: *mut c_void,
        recent: *mut c_void,
        pattern: *mut c_void,
        sink: ByteSink,
    ) -> i32;
    fn rustshot_save_profile_name(
        bytes: *const u8,
        len: usize,
        jpeg: bool,
        target: *mut c_void,
        sink: ByteSink,
    ) -> i32;
    fn rustshot_save_profile_choose(token: u64, reply: Completion) -> i32;
    fn rustshot_save_profile_apply(
        values: Values,
        bytes: *const u8,
        len: usize,
        recent: bool,
        token: u64,
        reply: Completion,
    ) -> i32;
}

fn error(code: i32) -> String {
    match code {
        1 => tr!("请在主线程修改保存设置。", "Use Save & Output on the main thread."),
        3 => tr!("请先完成当前的保存操作。", "Finish the current save operation first."),
        4 => tr!("请检查文件名模板、质量或完成动作。", "Check the name template, quality or finish action."),
        5 => tr!(
            "设置已更改，本次未保存。请取消草稿或重新加载后再试。",
            "Settings changed. Nothing was saved. Cancel the draft or reload before trying again."
        ),
        6 => tr!(
            "设置未保存。请检查目录权限。若配置文件已被修改，请重启并核对设置。",
            "Nothing was saved. Check folder permissions. If the profile changed on disk, restart and review the settings."
        ),
        _ => tr!(
            "无法读取保存设置，请检查本地配置或使用原生设置窗口修复。",
            "Save settings unavailable. Check the profile or repair it in the native settings window."
        ),
    }
    .to_owned()
}

/// An in-memory snapshot on the AppKit thread. No folder is opened or probed.
pub fn save_profile() -> Result<SaveProfile, String> {
    let mut fields = Values::default();
    let mut folder = Vec::<u8>::new();
    let mut recent = Vec::<u8>::new();
    let mut pattern = Vec::<u8>::new();
    // All three sink calls finish before the native function returns.
    let status = unsafe {
        rustshot_save_profile_get(
            &mut fields,
            ptr::from_mut(&mut folder).cast(),
            ptr::from_mut(&mut recent).cast(),
            ptr::from_mut(&mut pattern).cast(),
            copy_bytes,
        )
    };
    if status != 0 || folder.is_empty() || pattern.is_empty() {
        return Err(error(status));
    }
    Ok(SaveProfile {
        directory: String::from_utf8(folder).map_err(|_| error(2))?,
        recent: (!recent.is_empty())
            .then(|| String::from_utf8(recent))
            .transpose()
            .map_err(|_| error(2))?,
        pattern: String::from_utf8(pattern).map_err(|_| error(2))?,
        quality: fields.quality,
        finish: fields.finish,
        jpeg: fields.jpeg,
        history: fields.history,
        revision: fields.revision,
    })
}

fn name(pattern: Option<&str>, jpeg: bool) -> Result<String, String> {
    // NULL asks for the localized default. An empty draft is a validation error.
    let (bytes, len) = pattern.map_or((ptr::null(), 0), |s| (s.as_ptr(), s.len()));
    let mut buffer = Vec::<u8>::new();
    let status = unsafe {
        rustshot_save_profile_name(
            bytes,
            len,
            jpeg,
            ptr::from_mut(&mut buffer).cast(),
            copy_bytes,
        )
    };
    let text = String::from_utf8(buffer).map_err(|_| error(4))?;
    if text.is_empty() {
        Err(error(status))
    } else if status == 0 {
        Ok(text)
    } else {
        Err(text)
    }
}

/// The native form's local-time 1920 × 1080 sample, including the extension.
pub fn preview_save_name(draft: &SaveProfile) -> Result<String, String> {
    name(Some(&draft.pattern), draft.jpeg)
}

pub fn default_save_pattern() -> String {
    name(None, false).unwrap_or_else(|_| "Screenshot_{date}_{time}_{width}x{height}".into())
}

#[cfg(any(debug_assertions, test))]
pub fn fixture_save_profile() -> SaveProfile {
    SaveProfile {
        directory: "/synthetic/Pictures/RaiShot".into(),
        recent: Some("/synthetic/Exports".into()),
        pattern: default_save_pattern(),
        jpeg: false,
        quality: 90,
        history: true,
        finish: 0,
        revision: u64::MAX,
    }
}

// AppKit accepts and completes operations on the same thread. A stale or
// repeated completion must never consume the closure of another request.
thread_local! {
    static NEXT: Cell<u64> = const { Cell::new(0) };
    static PENDING: RefCell<Option<(u64, Reply)>> = const { RefCell::new(None) };
}

fn take(token: u64) -> Option<Reply> {
    PENDING.with(|slot| {
        slot.borrow_mut()
            .take_if(|(id, _)| *id == token)
            .map(|(_, reply)| reply)
    })
}

extern "C" fn complete(token: u64, status: i32) {
    if let Some(reply) = take(token) {
        let result = if status == 0 { Ok(()) } else { Err(error(status)) };
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| reply(result)));
    }
}

fn request(reply: Reply, start: impl FnOnce(u64, Completion) -> i32) -> Result<(), String> {
    if PENDING.with(|slot| slot.borrow().is_some()) {
        return Err(error(3));
    }
    let token = NEXT.with(|next| {
        let id = next.get().wrapping_add(1).max(1);
        next.set(id);
        id
    });
    PENDING.with(|slot| *slot.borrow_mut() = Some((token, reply)));
    let status = start(token, complete);
    if status != 0 {
        drop(take(token));
        return Err(error(status));
    }
    Ok(())
}

/// Present the existing folder picker. A cancellation also returns an
/// unchanged snapshot via a subsequent call to save_profile().
pub fn choose_save_folder(
    reply: impl FnOnce(Result<(), String>) + Send + 'static,
) -> Result<(), String> {
    request(Box::new(reply), |token, finish| unsafe {
        rustshot_save_profile_choose(token, finish)
    })
}

fn commit(
    base: &SaveProfile,
    draft: &SaveProfile,
    recent: bool,
    reply: Reply,
) -> Result<(), String> {
    if base.revision != draft.revision
        || base.directory != draft.directory
        || base.recent != draft.recent
        || (recent && base.recent.is_none())
        || save_profile()? != *base
    {
        return Err(error(5));
    }
    if !(1..=100).contains(&draft.quality) || draft.finish > 4 {
        return Err(error(4));
    }
    if !recent {
        preview_save_name(draft)?;
    }
    let values = Values {
        revision: base.revision,
        quality: draft.quality,
        finish: draft.finish,
        jpeg: draft.jpeg,
        history: draft.history,
    };
    // Native code copies the template before queuing work. Never send paths.
    request(reply, |token, finish| unsafe {
        rustshot_save_profile_apply(
            values,
            draft.pattern.as_ptr(),
            draft.pattern.len(),
            recent,
            token,
            finish,
        )
    })
}

/// Schedule a checked non-folder update. An immediate error never calls the
/// reply. Otherwise it runs once on the AppKit thread after the queue finishes.
pub fn apply_save_profile(
    base: &SaveProfile,
    draft: &SaveProfile,
    reply: impl FnOnce(Result<(), String>) + Send + 'static,
) -> Result<(), String> {
    commit(base, draft, false, Box::new(reply))
}

/// Use only the current profile's last successful local image destination.
pub fn use_recent_save_folder(
    base: &SaveProfile,
    reply: impl FnOnce(Result<(), String>) + Send + 'static,
) -> Result<(), String> {
    commit(base, base, true, Box::new(reply))
}

#[cfg(feature = "smoke-tests")]
pub(super) fn check_workspace() -> i32 {
    unsafe extern "C" {
        fn rustshot_save_profile_smoke(exercise: extern "C" fn(i32) -> i32) -> i32;
        fn rustshot_save_profile_wait() -> bool;
    }
    fn update(base: &SaveProfile, draft: Option<&SaveProfile>) -> Result<SaveProfile, i32> {
        let (tx, rx) = std::sync::mpsc::channel();
        let reply = move |result| {
            let _ = tx.send(result);
        };
        match draft {
            Some(draft) => apply_save_profile(base, draft, reply),
            None => use_recent_save_folder(base, reply),
        }
        .map_err(|_| 1620)?;
        let busy = apply_save_profile(base, base, |_| {}).is_err();
        if !unsafe { rustshot_save_profile_wait() } || !busy || rx.try_recv() != Ok(Ok(())) {
            return Err(1621);
        }
        save_profile().map_err(|_| 1622)
    }
    fn replacement(equivalent: bool) -> Result<(), i32> {
        let base = save_profile().map_err(|_| 1631)?;
        let mut draft = base.clone();
        draft.quality = if equivalent { 72 } else { 71 };
        let (tx, rx) = std::sync::mpsc::channel();
        apply_save_profile(&base, &draft, move |result| {
            let _ = tx.send(result);
        })
        .map_err(|_| 1632)?;
        if !unsafe { rustshot_save_profile_wait() }
            || rx.try_recv() != Ok(Err(error(if equivalent { 5 } else { 6 })))
        {
            return Err(1633);
        }
        let fresh = save_profile().map_err(|_| 1634)?;
        if !equivalent {
            return if fresh == base { Ok(()) } else { Err(1635) };
        }
        let mut expected = base.clone();
        expected.revision = fresh.revision;
        if fresh != expected
            || fresh.revision == base.revision
            || apply_save_profile(&base, &draft, |_| {}).is_ok()
        {
            return Err(1636);
        }
        // Simulate cancelling the stale draft, reloading and explicitly saving.
        let mut retry = fresh.clone();
        retry.quality = 72;
        let saved = update(&fresh, Some(&retry))?;
        retry.revision = saved.revision;
        if saved != retry {
            return Err(1637);
        }
        Ok(())
    }
    fn exercise(phase: i32) -> Result<(), i32> {
        if phase != 0 {
            return replacement(phase == 1);
        }
        let base = save_profile().map_err(|_| 1623)?;
        let mut draft = base.clone();
        draft.directory = "/synthetic".into();
        if apply_save_profile(&base, &draft, |_| {}).is_ok() {
            return Err(1624);
        }
        draft = base.clone();
        draft.pattern = "../{width}".into();
        if apply_save_profile(&base, &draft, |_| {}).is_ok() {
            return Err(1625);
        }
        draft.pattern = "工作台_{width}x{height}".into();
        draft.finish = 4;
        draft.jpeg = true;
        draft.quality = 73;
        if preview_save_name(&draft).as_deref() != Ok("工作台_1920x1080.jpg") {
            return Err(1626);
        }
        let saved = update(&base, Some(&draft))?;
        if saved.recent != base.recent || saved.directory != base.directory ||
            apply_save_profile(&base, &draft, |_| {}).is_ok()
        {
            return Err(1627);
        }
        let moved = update(&saved, None)?;
        if moved.recent.is_some() || Some(&moved.directory) != base.recent.as_ref() {
            return Err(1628);
        }
        draft = moved.clone();
        draft.history = false;
        let private = update(&moved, Some(&draft))?;
        if private.history || private.recent.is_some() || use_recent_save_folder(&private, |_| {}).is_ok() {
            return Err(1629);
        }
        Ok(())
    }
    extern "C" fn probe(phase: i32) -> i32 {
        std::panic::catch_unwind(|| exercise(phase))
            .unwrap_or(Err(1630))
            .err()
            .unwrap_or(0)
    }
    unsafe { rustshot_save_profile_smoke(probe) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_save_preview_uses_native_rules_without_installing_a_profile() {
        let mut draft = fixture_save_profile();
        assert!(preview_save_name(&draft).unwrap().ends_with("_1920x1080.png"));
        draft.jpeg = true;
        draft.pattern = "Test_{width}x{height}".into();
        assert_eq!(preview_save_name(&draft).unwrap(), "Test_1920x1080.jpg");
        for bad in ["", "../x", ".hidden", "a\0b", "{unknown}", "OneDrive-test"] {
            draft.pattern = bad.into();
            assert!(preview_save_name(&draft).is_err());
        }
        assert!(save_profile().is_err());
        assert!(apply_save_profile(&draft, &draft, |_| {}).is_err());
    }

    #[test]
    fn workspace_save_replies_ignore_reentry_stale_and_duplicate_completions() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut id = 0;
        request(
            Box::new(move |result| tx.send(result).unwrap()),
            |token, _| {
                id = token;
                0
            },
        )
        .unwrap();
        assert!(request(Box::new(|_| {}), |_, _| 0).is_err());
        complete(id.wrapping_sub(1), 6);
        assert!(rx.try_recv().is_err());
        complete(id, 0);
        complete(id, 6);
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [Ok(())]);
        assert!(request(Box::new(|_| {}), |_, _| 3).is_err());
        assert!(PENDING.with(|slot| slot.borrow().is_none()));
    }
}
