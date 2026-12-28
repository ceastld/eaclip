//! Local file verification and commit boundary for the desktop OCR worker.
use super::{HostState, StoreError};
use crate::model::sha256_hex;
use crate::storage_core::resources::{self, LocatorBase, ResourceResolver};

const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;

impl HostState {
    pub fn pending_history_ocr_ids(&self) -> Result<Vec<String>, StoreError> {
        self.store().lock().pending_history_ocr()
    }

    pub fn refresh_history_ocr_search(&self) {
        let inner = self.inner.lock();
        if inner.clipboard_search_active && inner.window_visible {
            inner.capture.push("clipChanged", super::clip_changed_ts());
        }
    }

    /// Called by a single blocking worker. No image IO or OCR on capture,
    /// search or UI threads, and no host/store locks across those operations.
    pub fn index_history_image(
        &self,
        id: &str,
        recognize: impl FnOnce(&[u8]) -> Option<String>,
    ) -> Result<bool, StoreError> {
        let (store, library) = {
            let inner = self.inner.lock();
            (inner.store.clone(), inner.paths.image_library.clone())
        };
        let Some(item) = store.lock().history_ocr_candidate(id)? else {
            return Ok(false);
        };
        let Some(path) = item.image_path.as_deref() else {
            return Ok(false);
        };
        let Ok((library, _guards)) = resources::hold_local_directory(&library) else {
            return Ok(false);
        };
        let Ok(path) = ResourceResolver::new(&library, &[])
            .and_then(|resolver| resolver.resolve(path, LocatorBase::Absolute))
        else {
            return Ok(false);
        };
        let Ok(bytes) = resources::read_local_file_bounded(&path, MAX_FILE_BYTES) else {
            return Ok(false);
        };
        drop(_guards);
        if !sha256_hex(&bytes).eq_ignore_ascii_case(&item.content_hash) {
            return Ok(false);
        }
        // Distinguish unavailable engines / decode errors from a real negative.
        // Leave failures eligible for another attempt on a subsequent launch.
        let Some(text) = recognize(&bytes) else {
            return Ok(false);
        };
        let saved = store.lock().save_history_ocr(&item, &text)?;
        Ok(saved)
    }
}
