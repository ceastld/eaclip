//! The optional local gallery indexes only explicit imports and completed saves.
//! All public operations run on the application main thread. Media decoding
//! and index transactions are handled on separate native queues.

use std::{os::unix::ffi::OsStrExt, path::Path};

unsafe extern "C" {
    fn rustshot_gallery_install(root: *const u8, len: usize) -> i32;
    fn rustshot_gallery_show() -> i32;
    fn rustshot_gallery_busy() -> bool;
    #[cfg(test)]
    fn rustshot_gallery_test_catalog() -> bool;
    #[cfg(test)]
    fn rustshot_gallery_test_media() -> bool;
    #[cfg(test)]
    fn rustshot_gallery_test_copy() -> bool;
}

fn checked(code: i32) -> Result<(), String> {
    match code {
        0 => Ok(()),
        1 => Err("请在应用主线程打开图库。".into()),
        2 => Err("图库需要可写的本地数据目录。".into()),
        3 => Err("图库已绑定到其他数据目录。".into()),
        _ => Err("当前运行环境未启用图库。".into()),
    }
}

/// Bind the gallery once to this live profile. Do not install in fixtures,
/// isolated hosts or headless processes. No existing media are scanned.
pub fn install(root: &Path) -> Result<(), String> {
    let bytes = root.as_os_str().as_bytes();
    if !root.is_absolute() || root.parent().is_none() || bytes.contains(&0) {
        return checked(2);
    }
    // Objective-C copies the absolute path during this call.
    checked(unsafe { rustshot_gallery_install(bytes.as_ptr(), bytes.len()) })
}

pub fn show() -> Result<(), String> {
    checked(unsafe { rustshot_gallery_show() })
}

/// True until pending catalog changes finish their atomic write.
pub fn is_busy() -> bool {
    unsafe { rustshot_gallery_busy() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gallery_rejects_invalid_roots_before_touching_the_disk() {
        for root in ["", ".", "relative", "/", "/a\0b"] {
            assert!(install(Path::new(root)).is_err());
        }
    }

    #[test]
    fn gallery_catalog_roundtrips_and_never_follows_links_or_deletes_media() {
        // Creates only a unique, synthetic scratch folder. No live installation.
        assert!(unsafe { rustshot_gallery_test_catalog() });
    }

    #[test]
    fn gallery_previews_synthetic_pixels_and_filters_synthetic_metadata() {
        assert!(unsafe { rustshot_gallery_test_media() });
    }

    #[test]
    fn gallery_copy_preserves_newer_text_on_a_private_pasteboard() {
        assert!(
            unsafe { rustshot_gallery_test_copy() },
            "需要 macOS 剪贴板服务才能验证图库延迟复制"
        );
    }
}
