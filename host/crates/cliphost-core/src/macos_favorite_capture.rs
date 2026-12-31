//! Save exactly one in-memory region into the folder chosen before capture.
//! The guard travels with the image through publication and SQLite commit.
use super::*;
use std::sync::Weak;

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

pub(super) enum Target<'a> {
    Page(Option<&'a str>),
    Sidebar {
        source: &'a str,
        group: &'a str,
        session: Weak<()>,
    },
}

struct Sidebar {
    source: String,
    group_selected: bool,
    // The GPUI column owns the only strong reference for this projection.
    session: Weak<()>,
}

pub(super) struct Binding {
    lease: u64,
    generation: u64,
    current: fn(u64) -> bool,
    store: Weak<Mutex<AppStore>>,
    library: PathBuf,
    sidebar: Option<Sidebar>,
}

impl Binding {
    // Runs under HostInner, including immediately before the transaction commits.
    pub(super) fn verify(&self, inner: &HostInner) -> Result<&'static str, String> {
        if !inner
            .native_context_menu
            .is_some_and(|menu| menu.owner == "clipboard" && menu.id == self.lease)
            || self.store.as_ptr() != Arc::as_ptr(&inner.store)
            || self.library != inner.paths.image_library
            || !(self.current)(self.generation)
        {
            return Err(expired());
        }
        let Some(sidebar) = &self.sidebar else {
            return Ok("/favorites");
        };
        if sidebar.session.strong_count() == 0
            || !inner.config.clip_list_phrase_column
            || inner.config.clip_list_phrase_folder_id.as_ref() != Some(&sidebar.source)
        {
            return Err(expired());
        }
        Ok("/clipboard")
    }

    pub(super) fn verify_folder(
        &self,
        rows: &[FavorRecord],
        parent: Option<&str>,
    ) -> Result<(), String> {
        let Some(sidebar) = &self.sidebar else {
            return Ok(());
        };
        let source = &sidebar.source;
        if !source.is_empty() && !rows.iter().any(|r| r.is_folder && r.id == *source) {
            return Err(expired());
        }
        if !sidebar.group_selected {
            // The All tab uses the configured source. Only an explicitly
            // configured empty source may resolve to the Favorites root.
            if parent != (!source.is_empty()).then_some(source.as_str()) {
                return Err(expired());
            }
            return Ok(());
        }
        let id = parent.ok_or_else(expired)?;
        // Same effective Children edges as favor_tree, including shared
        // folders and older records which only have ParentId.
        let edges = crate::panel::effective_children(rows);
        let direct = if source.is_empty() {
            rows.iter()
                .any(|r| r.id == id && r.parent_id.as_ref().is_none_or(String::is_empty))
                && !edges.values().flatten().any(|child| child == id)
        } else {
            edges
                .get(source)
                .is_some_and(|children| children.iter().any(|child| child == id))
        };
        direct.then_some(()).ok_or_else(expired)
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
        MacFavoriteCapture::prepare(
            self,
            Target::Page(parent),
            revision,
            ticket,
            lease,
            generation,
            current,
        )
    }

    /// The pair is (configured source, selected tab). Keep the two separate
    /// so a missing tab cannot be mistaken for an explicit root selection.
    pub fn macos_prepare_sidebar_capture(
        &self,
        (source, group): (&str, &str),
        session: Weak<()>,
        revision: &str,
        ticket: &NativeClipboardActionRequest,
        lease: u64,
        generation: u64,
        current: fn(u64) -> bool,
    ) -> Result<MacFavoriteCapture, String> {
        self.check_favorite_capture()?;
        MacFavoriteCapture::prepare(
            self,
            Target::Sidebar {
                source,
                group,
                session,
            },
            revision,
            ticket,
            lease,
            generation,
            current,
        )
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
        target: Target<'_>,
        revision: &str,
        ticket: &NativeClipboardActionRequest,
        lease: u64,
        generation: u64,
        current: fn(u64) -> bool,
    ) -> Result<Self, String> {
        let (parent, sidebar) = match target {
            Target::Page(parent) => (parent, None),
            Target::Sidebar {
                source,
                group,
                session,
            } => {
                if !source.is_empty()
                    && (source.trim().is_empty()
                        || crate::panel::is_root_folder_id(source)
                        || crate::panel::is_orphans_folder_id(source))
                {
                    return Err(expired());
                }
                let destination = if group.is_empty() { source } else { group };
                (
                    (!destination.is_empty()).then_some(destination),
                    Some(Sidebar {
                        source: source.to_owned(),
                        group_selected: !group.is_empty(),
                        session,
                    }),
                )
            }
        };
        let inner = host.inner.lock();
        let binding = Binding {
            lease,
            generation,
            current,
            store: Arc::downgrade(&inner.store),
            library: inner.paths.image_library.clone(),
            sidebar,
        };
        drop(inner);
        let selection = Selection::bind(host, parent, revision, ticket, Some(binding))?;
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
