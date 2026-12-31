//! Profile-bound gallery access for the host's screenshot page. Paths stay
//! with the native catalog. A key can only address a row from a live list.
use std::ffi::c_void;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Kind {
    Image,
    Gif,
    Movie,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub key: String,
    pub name: String,
    pub kind: Kind,
    pub added: i64,
    pub size: u64,
    pub starred: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Action {
    Preview = 0,
    Copy = 2,
    Pin = 4,
    Edit = 3,
    Convert = 5,
    SaveMovie = 6,
    Star = 100,
}

/// Unlike the one-row toggle, Star and Unstar specify an explicit target.
/// Mixed selections and retries can never reverse an already-correct star.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum BatchAction {
    Reveal = 1,
    Pin = 4,
    Stitch = 10,
    Pdf = 11,
    Export = 12,
    Inspect = 13,
    Adjust = 14,
    Gif = 15,
    Star = 101,
    Unstar = 102,
}

// Native copies this fixed-size array synchronously. Never pass a caller's
// filename, URL or a pointer to a Rust string into a queued operation.
#[derive(Clone, Copy)]
#[repr(C)]
struct BatchItem {
    key: [u8; 64],
    size: u64,
    added: i64,
    kind: u32,
    starred: u32,
}

type RowSink =
    unsafe extern "C" fn(*mut c_void, *const u8, *const u8, usize, u32, i64, u64, bool) -> bool;
type PngSink = unsafe extern "C" fn(*mut c_void, *const u8, usize);

unsafe extern "C" {
    fn rustshot_embedded_list(context: *mut c_void, sink: RowSink) -> i32;
    fn rustshot_embedded_thumbnail(key: *const u8, context: *mut c_void, sink: PngSink);
    fn rustshot_embedded_dimensions(key: *const u8, observed: *mut u64) -> u64;
    fn rustshot_embedded_check_dimensions(
        epoch: u64,
        keys: *const u8,
        count: usize,
        valid: *mut u8,
    ) -> bool;
    fn rustshot_embedded_perform(item: *const BatchItem, action: u32) -> i32;
    fn rustshot_embedded_batch(items: *const BatchItem, count: usize, action: u32) -> i32;
    fn rustshot_embedded_revision() -> u64;
    fn rustshot_embedded_cancel();
    fn rustshot_embedded_cancel_command();
    fn rustshot_embedded_result() -> i32;
}

fn valid_key(key: &str) -> bool {
    key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit())
}

fn failure(status: i32) -> String {
    let message = match status {
        1 => tr!("请从截图页重试。", "Try again from the screenshot page."),
        2 => tr!("本机图库不可用。", "The local gallery is unavailable."),
        3 => tr!(
            "记录或原文件已变化，请刷新。",
            "The entry or file changed. Refresh and try again."
        ),
        4 => tr!(
            "当前媒体不支持此操作。",
            "This action is unavailable for this media."
        ),
        5 => tr!(
            "图库正在处理其他操作。",
            "Another gallery action is in progress."
        ),
        6 => tr!(
            "剪贴板已变化，已取消复制。",
            "Clipboard changed. Copy cancelled."
        ),
        7 => tr!(
            "无法更新星标，请刷新后重试。",
            "Could not update the star. Refresh and try again."
        ),
        9 => tr!(
            "请选择 1 至 128 个不同的项目。",
            "Select 1–128 distinct entries."
        ),
        10 => tr!(
            "请检查静态图片的数量和大小限制。",
            "Check the still image count and size limits."
        ),
        11 => tr!(
            "部分图片无法读取，整批已取消。",
            "One or more images could not be read. Batch cancelled."
        ),
        12 => tr!(
            "请选择不超过 512 MiB 的本机视频。",
            "Choose a local video up to 512 MiB."
        ),
        _ => tr!(
            "操作失败，请检查文件和大小限制。",
            "Action failed. Check the file and size limits."
        ),
    };
    message.into()
}

fn checked(status: i32) -> Result<(), String> {
    if status == 0 {
        Ok(())
    } else {
        Err(failure(status))
    }
}

unsafe extern "C" fn receive(
    context: *mut c_void,
    key: *const u8,
    name: *const u8,
    len: usize,
    kind: u32,
    added: i64,
    size: u64,
    starred: bool,
) -> bool {
    if context.is_null() || key.is_null() || name.is_null() || !(1..=16384).contains(&len) {
        return false;
    }
    // Native buffers are borrowed only for this synchronous callback.
    let rows = unsafe { &mut *context.cast::<Vec<Entry>>() };
    let key = unsafe { std::slice::from_raw_parts(key, 64) };
    let name = unsafe { std::slice::from_raw_parts(name, len) };
    let (Ok(key), Ok(name)) = (std::str::from_utf8(key), std::str::from_utf8(name)) else {
        return false;
    };
    if !valid_key(key) || rows.len() >= 2000 || name.contains('/') || size == 0 {
        return false;
    }
    let kind = match kind {
        0 => Kind::Image,
        1 => Kind::Gif,
        2 => Kind::Movie,
        _ => return false,
    };
    rows.push(Entry {
        key: key.into(),
        name: name.into(),
        kind,
        added,
        size,
        starred,
    });
    true
}

/// Worker only. Reads the index, without scanning or opening the media.
pub fn list() -> Result<Vec<Entry>, String> {
    let mut rows = Vec::<Entry>::new();
    checked(unsafe { rustshot_embedded_list((&raw mut rows).cast(), receive) })?;
    Ok(rows)
}

unsafe extern "C" fn receive_png(context: *mut c_void, data: *const u8, len: usize) {
    if !context.is_null() && !data.is_null() && (8..=512 * 1024).contains(&len) {
        let bytes = unsafe { std::slice::from_raw_parts(data, len) };
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            unsafe { *context.cast::<Option<Vec<u8>>>() = Some(bytes.to_vec()) };
        }
    }
}

/// The opaque key and the catalog epoch are bound to the same measurement.
#[derive(Clone, Copy, Debug)]
pub struct DimensionHit {
    pub size: (u32, u32),
    key: [u8; 64],
    epoch: u64,
}

/// Worker only. Retain the lookup identity for a final, metadata-only check.
pub fn measure_dimensions(entry: &Entry) -> Option<DimensionHit> {
    if !valid_key(&entry.key) {
        return None;
    }
    let key: [u8; 64] = entry.key.as_bytes().try_into().ok()?;
    let mut epoch = 0;
    let raw = unsafe { rustshot_embedded_dimensions(key.as_ptr(), &mut epoch) };
    let (w, h) = ((raw >> 32) as u32, raw as u32);
    (w > 0 && h > 0 && epoch != 0).then_some(DimensionHit {
        size: (w, h),
        key,
        epoch,
    })
}

pub fn dimensions(entry: &Entry) -> Option<(u32, u32)> {
    measure_dimensions(entry).map(|hit| hit.size)
}

/// Worker only. One flag per input, or None if the entire scan expired.
pub fn current_dimension_hits(hits: &[DimensionHit]) -> Option<Vec<bool>> {
    let epoch = hits.first()?.epoch;
    if hits.len() > 2000 || hits.iter().any(|hit| hit.epoch != epoch) {
        return None;
    }
    let keys: Vec<[u8; 64]> = hits.iter().map(|hit| hit.key).collect();
    let mut valid = vec![0u8; hits.len()];
    // Native consumes the contiguous keys synchronously, writes one byte
    // per row, and never stores either pointer. Discard partial results.
    let current = unsafe {
        rustshot_embedded_check_dimensions(
            epoch,
            keys.as_ptr().cast(),
            keys.len(),
            valid.as_mut_ptr(),
        )
    };
    current.then(|| valid.into_iter().map(|bit| bit == 1).collect())
}

/// Worker only. Returns a small PNG or None for unavailable or stale media.
pub fn thumbnail(entry: &Entry) -> Option<Vec<u8>> {
    if !valid_key(&entry.key) {
        return None;
    }
    let mut output: Option<Vec<u8>> = None;
    unsafe {
        rustshot_embedded_thumbnail(entry.key.as_ptr(), (&raw mut output).cast(), receive_png)
    };
    output
}

impl BatchItem {
    fn encode(entry: &Entry) -> Result<Self, String> {
        if !valid_key(&entry.key) || !(1..=i64::MAX as u64).contains(&entry.size) {
            return Err(failure(3));
        }
        let mut key = [0; 64];
        key.copy_from_slice(entry.key.as_bytes());
        Ok(Self {
            key,
            size: entry.size,
            added: entry.added,
            kind: entry.kind as u32,
            starred: u32::from(entry.starred),
        })
    }
}

fn single_item(entry: &Entry, action: Action) -> Result<BatchItem, String> {
    let item = BatchItem::encode(entry)?;
    if (entry.kind != Kind::Image && matches!(action, Action::Pin | Action::Edit))
        || (entry.kind != Kind::Movie && matches!(action, Action::Convert | Action::SaveMovie))
    {
        return Err(failure(4));
    }
    // Large movies remain streamable. Only the frame/GIF tool has this cap.
    if action == Action::Convert && entry.size > 512 * 1024 * 1024 {
        return Err(failure(12));
    }
    if entry.kind != Kind::Movie && action != Action::Star && entry.size > 64 * 1024 * 1024 {
        return Err(failure(10));
    }
    Ok(item)
}

/// Main thread. Success means accepted. Poll take_result for completion.
/// GIF previews use the first frame. Copy retains the original GIF.
pub fn perform(entry: &Entry, action: Action) -> Result<(), String> {
    let item = single_item(entry, action)?;
    checked(unsafe { rustshot_embedded_perform(&item, action as u32) })
}

fn batch_items(entries: &[Entry], action: BatchAction) -> Result<Vec<BatchItem>, String> {
    if !(1..=128).contains(&entries.len()) {
        return Err(failure(9));
    }
    if !matches!(
        action,
        BatchAction::Star | BatchAction::Unstar | BatchAction::Reveal
    ) {
        if entries.iter().any(|entry| entry.kind != Kind::Image) {
            return Err(failure(4));
        }
        if !super::accepts_images(action as u32, entries.iter().map(|e| e.size as usize)) {
            return Err(failure(10));
        }
    }
    let mut seen = std::collections::HashSet::with_capacity(entries.len());
    let mut items = Vec::with_capacity(entries.len());
    for entry in entries {
        if !seen.insert(&entry.key) {
            return Err(failure(9));
        }
        items.push(BatchItem::encode(entry)?);
    }
    Ok(items)
}

/// Main thread. Validate and hand off the entire selection in caller order.
/// Star, Unstar and Reveal accept mixed media. The other actions take still
/// images only. Inspect measures one or compares two. Export splits a single
/// image. Gif preselects animation. Shares perform's one pending command,
/// cancellation token and completion slot. Success here means accepted.
pub fn perform_batch(entries: &[Entry], action: BatchAction) -> Result<(), String> {
    let items = batch_items(entries, action)?;
    checked(unsafe { rustshot_embedded_batch(items.as_ptr(), items.len(), action as u32) })
}

/// No I/O. Changes on installation, catalog updates and page cancellation.
pub fn revision() -> u64 {
    unsafe { rustshot_embedded_revision() }
}

/// Main thread. Invalidate outstanding lookups and actions when leaving the page.
pub fn cancel_pending() {
    unsafe { rustshot_embedded_cancel() }
}

/// Main thread. Only the owner of an accepted command may abandon it.
/// Keep other mounted windows' reads and catalog revisions intact.
pub fn cancel_command() {
    unsafe { rustshot_embedded_cancel_command() }
}

/// Main thread. Consume a single completion, if available.
pub fn take_result() -> Option<Result<(), String>> {
    let code = unsafe { rustshot_embedded_result() };
    (code >= 0).then(|| checked(code))
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C" {
        fn rustshot_embedded_window_fixture() -> bool;
        fn rustshot_embedded_batch_fixture(
            context: *mut c_void,
            sink: RowSink,
            select: unsafe extern "C" fn(*const c_void, *mut BatchItem, usize) -> bool,
        ) -> i32;
        fn rustshot_embedded_fixture(
            context: *mut c_void,
            sink: RowSink,
            output: *mut c_void,
            png_sink: PngSink,
        ) -> i32;
    }

    #[test]
    fn macos_embedded_gallery_abandoning_a_command_keeps_other_window_reads_valid() {
        assert!(unsafe { rustshot_embedded_window_fixture() });
    }

    #[test]
    fn macos_embedded_movie_tools_bind_metadata_and_separate_streaming_from_conversion() {
        let mut entry = Entry {
            key: "0123456789abcdef".repeat(4),
            name: "一段录屏.mp4".into(),
            kind: Kind::Movie,
            added: 123456789,
            size: 512 * 1024 * 1024,
            starred: true,
        };
        let item = single_item(&entry, Action::Convert).unwrap();
        assert_eq!(item.key.as_slice(), entry.key.as_bytes());
        assert_eq!(item.size, entry.size);
        assert_eq!(item.added, entry.added);
        assert_eq!((item.kind, item.starred), (2, 1));
        entry.size += 1;
        assert!(single_item(&entry, Action::Convert).is_err());
        for action in [
            Action::SaveMovie,
            Action::Preview,
            Action::Copy,
            Action::Star,
        ] {
            assert!(single_item(&entry, action).is_ok());
        }
        for size in [0, u64::MAX] {
            entry.size = size;
            assert!(single_item(&entry, Action::SaveMovie).is_err());
            assert!(batch_items(std::slice::from_ref(&entry), BatchAction::Reveal).is_err());
        }
        for kind in [Kind::Gif, Kind::Image] {
            entry.kind = kind;
            entry.size = 64 * 1024 * 1024;
            assert!(single_item(&entry, Action::Convert).is_err());
            assert!(single_item(&entry, Action::SaveMovie).is_err());
            assert!(single_item(&entry, Action::Copy).is_ok());
            entry.size += 1;
            assert!(single_item(&entry, Action::Copy).is_err());
            assert!(single_item(&entry, Action::Star).is_ok());
        }
    }

    #[test]
    fn macos_embedded_batch_limits_media_and_duplicate_keys() {
        use BatchAction::*;
        let mut rows: Vec<_> = (0..129)
            .map(|i| Entry {
                key: format!("{i:064x}"),
                name: "same.png".into(),
                kind: Kind::Image,
                added: 100,
                size: 1024,
                starred: i % 2 == 1,
            })
            .collect();
        for action in [Reveal, Star, Unstar, Pin, Inspect, Export, Pdf, Stitch, Gif] {
            assert!(batch_items(&[], action).is_err());
            assert!(batch_items(&rows, action).is_err());
            assert!(batch_items(&rows[..2], action).is_ok());
        }
        assert!(batch_items(&rows[..128], Pdf).is_ok());
        assert!(batch_items(&rows[..128], Stitch).is_ok());
        assert!(batch_items(&rows[..1], Export).is_ok());
        assert!(batch_items(&rows[..1], Stitch).is_err());
        assert!(batch_items(&rows[..1], Inspect).is_ok());
        assert!(batch_items(&rows[..1], Adjust).is_ok());
        assert!(batch_items(&rows[..2], Adjust).is_err());
        assert!(batch_items(&rows[..1], Gif).is_err());
        assert!(batch_items(&rows[..128], Gif).is_ok());
        assert!(batch_items(&rows[..3], Inspect).is_err());
        assert!(batch_items(&rows[..24], Pin).is_ok());
        assert!(batch_items(&rows[..25], Pin).is_err());
        rows[0].size = 32 * 1024 * 1024;
        rows[1].size = rows[0].size;
        assert!(batch_items(&rows[..2], Export).is_ok());
        assert!(batch_items(&rows[..3], Pdf).is_err());
        assert!(batch_items(&rows[..2], Gif).is_ok());
        assert!(batch_items(&rows[..3], Gif).is_err());
        rows[0].size += 1;
        assert!(batch_items(&rows[..1], Export).is_err());
        assert!(batch_items(&rows[..1], Adjust).is_ok());
        assert!(batch_items(&rows[..1], Inspect).is_ok());
        assert!(batch_items(&rows[..2], Inspect).is_err());
        rows[0].size = 64 * 1024 * 1024 + 1;
        assert!(batch_items(&rows[..1], Adjust).is_err());
        assert!(batch_items(&rows[..1], Inspect).is_err());
        rows[0].kind = Kind::Gif;
        rows[1].kind = Kind::Movie;
        rows[1].size = 1 << 35;
        for action in [Star, Unstar, Reveal] {
            assert!(batch_items(&rows[..128], action).is_ok());
        }
        rows[1].size = 1024;
        rows[0].size = 1024;
        for action in [Export, Pdf, Pin, Inspect, Stitch, Gif] {
            assert!(batch_items(&rows[..2], action).is_err());
        }
        assert!(batch_items(&rows[..1], Adjust).is_err());
        rows[1].key = rows[0].key.clone();
        assert!(perform_batch(&rows[..2], Star).is_err());
        rows[1].key = "/private/tmp/file.png".into();
        assert!(perform_batch(&rows[..2], Reveal).is_err());
    }

    // The native fixture sends three real catalog rows and receives a
    // deliberately reordered, non-contiguous selection. No app or windows.
    unsafe extern "C" fn select_pair(
        context: *const c_void,
        out: *mut BatchItem,
        count: usize,
    ) -> bool {
        if context.is_null() || out.is_null() || count != 2 {
            return false;
        }
        let rows = unsafe { &*context.cast::<Vec<Entry>>() };
        if rows.len() != 3 {
            return false;
        }
        let selected = [rows[2].clone(), rows[0].clone()];
        let Ok(items) = batch_items(&selected, BatchAction::Export) else {
            return false;
        };
        unsafe { out.copy_from_nonoverlapping(items.as_ptr(), count) };
        true
    }

    #[test]
    fn macos_embedded_batch_order_atomic_stars_stale_files_and_cancel_without_finder() {
        assert_eq!(std::mem::size_of::<BatchItem>(), 88);
        let mut rows = Vec::<Entry>::new();
        let code = unsafe {
            rustshot_embedded_batch_fixture((&raw mut rows).cast(), receive, select_pair)
        };
        assert_eq!(code, 0, "embedded batch fixture failed at step {code}");
        assert_eq!(rows[0].name, "a.png");
        assert!(rows[0].starred && !rows[2].starred);
    }

    #[test]
    fn macos_embedded_gallery_binds_profile_and_rejects_stale_media_and_cancelled_actions() {
        fn assert_send<T: Send>() {}
        assert_send::<Entry>();
        let mut rows = Vec::<Entry>::new();
        let mut png: Option<Vec<u8>> = None;
        let code = unsafe {
            rustshot_embedded_fixture(
                (&raw mut rows).cast(),
                receive,
                (&raw mut png).cast(),
                receive_png,
            )
        };
        assert_eq!(code, 0, "embedded gallery fixture failed at step {code}");
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.name, "Sample.png");
        assert_eq!(row.kind, Kind::Image);
        assert!(row.added > 0 && row.size > 0 && !row.starred);
        assert!(valid_key(&row.key));
        let png = png.expect("missing PNG thumbnail");
        assert!(png.len() >= 24);
        let width = u32::from_be_bytes(png[16..20].try_into().unwrap());
        let height = u32::from_be_bytes(png[20..24].try_into().unwrap());
        assert!((1..=240).contains(&width) && (1..=240).contains(&height));
        assert!(width.abs_diff(height * 2) <= 2);
    }

    #[test]
    fn macos_embedded_gallery_rejects_path_keys_and_non_image_edits() {
        let mut entry = Entry {
            key: "/private/tmp/Sample.png".into(),
            name: "Sample.png".into(),
            kind: Kind::Image,
            added: 1,
            size: 10,
            starred: false,
        };
        assert!(thumbnail(&entry).is_none());
        assert!(dimensions(&entry).is_none());
        let hit = DimensionHit {
            size: (600, 300),
            key: [b'a'; 64],
            epoch: 1,
        };
        let later = DimensionHit { epoch: 2, ..hit };
        assert!(current_dimension_hits(&[hit, later]).is_none());
        assert!(perform(&entry, Action::Copy).is_err());
        entry.key = "a".repeat(64);
        for kind in [Kind::Gif, Kind::Movie] {
            entry.kind = kind;
            assert!(perform(&entry, Action::Pin).is_err());
            assert!(perform(&entry, Action::Edit).is_err());
        }
    }
}
