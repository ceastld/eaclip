//! Read-only inspection of already authorized, in-memory image snapshots.
use crate::macos_image_tools::ImageToolsError;

#[repr(C)]
struct Snapshot {
    bytes: *const u8,
    len: usize,
}

unsafe extern "C" {
    fn rustshot_inspect_open(parts: *const Snapshot, count: usize) -> i32;
    fn rustshot_inspect_busy() -> bool;
    #[cfg(all(test, target_os = "macos"))]
    fn rustshot_inspect_geometry_fixture() -> i32;
    #[cfg(all(test, target_os = "macos"))]
    fn rustshot_inspect_image_fixture() -> i32;
}

fn valid_sizes(lengths: impl ExactSizeIterator<Item = usize>) -> bool {
    let mut remaining = 64 * 1024 * 1024;
    if !(1..=2).contains(&lengths.len()) {
        return false;
    }
    for len in lengths {
        if len == 0 || len > remaining {
            return false;
        }
        remaining -= len;
    }
    true
}

/// Present a single image or an ordered A/B comparison on the main thread.
/// The native side copies both slices before starting its decode worker.
pub fn open(images: &[Vec<u8>]) -> Result<(), ImageToolsError> {
    if !valid_sizes(images.iter().map(Vec::len)) {
        return Err(ImageToolsError::Selection);
    }
    let parts = images
        .iter()
        .map(|bytes| Snapshot {
            bytes: bytes.as_ptr(),
            len: bytes.len(),
        })
        .collect::<Vec<_>>();
    match unsafe { rustshot_inspect_open(parts.as_ptr(), parts.len()) } {
        0 => Ok(()),
        1 => Err(ImageToolsError::MainThread),
        2 => Err(ImageToolsError::Busy),
        _ => Err(ImageToolsError::Unavailable),
    }
}

/// A visible inspector has no pending edits and does not block quitting.
pub fn is_busy() -> bool {
    unsafe { rustshot_inspect_busy() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_inspect_limits() {
        let limit = 64 * 1024 * 1024;
        assert!(valid_sizes([limit].into_iter()));
        assert!(valid_sizes([1, limit - 1].into_iter()));
        assert!(!valid_sizes([limit, 1].into_iter()));
        assert!(!valid_sizes([1, usize::MAX].into_iter()));
        assert_eq!(open(&[]), Err(ImageToolsError::Selection));
        assert_eq!(open(&[vec![1], vec![]]), Err(ImageToolsError::Selection));
        assert_eq!(
            open(&[vec![1], vec![2], vec![3]]),
            Err(ImageToolsError::Selection)
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_inspect_geometry_and_distance() {
        assert_eq!(unsafe { rustshot_inspect_geometry_fixture() }, 0);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_inspect_decodes_samples_and_compares() {
        assert_eq!(unsafe { rustshot_inspect_image_fixture() }, 0);
    }
}
