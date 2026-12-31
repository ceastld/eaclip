//! Save exactly one in-memory region into the folder chosen before capture.
//! The guard travels with the image through publication and SQLite commit.
use super::*;

fn expired() -> String {
    tr(
        "截图设置或收藏位置已变化，请重新截图。",
        "Capture settings or the destination changed. Take a new screenshot.",
    )
    .into()
}

fn invalid() -> String {
    tr(
        "截图无效或过大，请缩小选区后重试（上限 32 MiB、3200 万像素）。",
        "Invalid or oversized screenshot. Select a smaller area (32 MiB and 32 MP maximum).",
    )
    .into()
}

pub(super) struct Binding {
    lease: u64,
    generation: u64,
    current: fn(u64) -> bool,
    store: std::sync::Weak<Mutex<AppStore>>,
    library: PathBuf,
}

impl Binding {
    // Runs under HostInner, including immediately before the transaction commits.
    pub(super) fn verify(&self, inner: &HostInner) -> Result<(), String> {
        if !inner
            .native_context_menu
            .is_some_and(|menu| menu.owner == "clipboard" && menu.id == self.lease)
            || self.store.as_ptr() != Arc::as_ptr(&inner.store)
            || self.library != inner.paths.image_library
            || !(self.current)(self.generation)
        {
            return Err(expired());
        }
        Ok(())
    }
}

/// One-shot capability. Cancelling drops the reveal hold without publishing a file.
pub struct MacFavoriteCapture(Selection);

impl HostState {
    fn check_favorite_capture(&self) -> Result<(), String> {
        if !self.capture_enabled()
            || crate::clipboard::is_headless()
            || crate::NATIVE_ACCEPTANCE_BUILD
            || std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() == Ok("1")
            || self
                .require_external_effects("capture to favorites")
                .is_err()
        {
            return Err(expired());
        }
        Ok(())
    }

    /// Worker only. Check the exact folder and tree before requesting screen
    /// access. The generation predicate must only read the atomic feature gate.
    pub fn macos_prepare_favorite_capture(
        &self,
        parent: Option<&str>,
        revision: &str,
        ticket: &NativeClipboardActionRequest,
        lease: u64,
        generation: u64,
        current: fn(u64) -> bool,
    ) -> Result<MacFavoriteCapture, String> {
        self.check_favorite_capture()?;
        MacFavoriteCapture::prepare(self, parent, revision, ticket, lease, generation, current)
    }

    /// Worker only. No clipboard read, pasteboard write, or history entry.
    pub fn macos_commit_favorite_capture(
        &self,
        capture: MacFavoriteCapture,
        png: Vec<u8>,
    ) -> Result<Value, String> {
        self.check_favorite_capture()?;
        capture.save(self, png, || {})
    }
}

impl MacFavoriteCapture {
    pub(super) fn prepare(
        host: &HostState,
        parent: Option<&str>,
        revision: &str,
        ticket: &NativeClipboardActionRequest,
        lease: u64,
        generation: u64,
        current: fn(u64) -> bool,
    ) -> Result<Self, String> {
        let mut selection = Selection::capture(host, parent, revision, ticket)?;
        let inner = host.inner.lock();
        selection.capture = Some(Binding {
            lease,
            generation,
            current,
            store: Arc::downgrade(&inner.store),
            library: inner.paths.image_library.clone(),
        });
        drop(inner);
        let capture = Self(selection);
        capture.check_destination(host)?;
        Ok(capture)
    }

    fn check_destination(&self, host: &HostState) -> Result<(), String> {
        let _operation = host.settings_operation.lock();
        self.0.verify(host)?;
        let paths = host.inner.lock().paths.clone();
        self.0.destination(&host.store().lock(), &paths)?;
        self.0.verify(host)
    }

    pub(super) fn save(
        self,
        host: &HostState,
        png: Vec<u8>,
        before_commit: impl FnOnce(),
    ) -> Result<Value, String> {
        self.0.verify(host)?;
        let dimensions = crate::invocation::favorite_png_dimensions(&png).map_err(|_| invalid())?;
        let image = crate::clipboard_sync::validate_image(&png).map_err(|_| invalid())?;
        if image.mime_type != "image/png" || dimensions != (image.width, image.height) {
            return Err(invalid());
        }
        self.check_destination(host)?;
        MacClipboardFavorite {
            selection: self.0,
            media: Media::Images(vec![(false, png)]),
        }
        .save(host, before_commit)
    }
}
