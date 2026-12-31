//! Annotate an immutable copy of the exact image shown in the item editor.
//! Loading a preview does not create a RustShot document or touch the pasteboard.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Annotation {
    target: EditorTarget,
    generation: u64,
    revision: String,
    digest: String,
    capture_epoch: u64,
}

fn stale() -> String {
    tr(
        "图片、编辑窗口或截图设置已变化，请重新打开此条目。",
        "The image, editor or capture setting changed. Reopen the item.",
    )
    .to_owned()
}

impl Annotation {
    fn new(
        target: &EditorTarget,
        generation: u64,
        detail: &Value,
        raster: &image_preview::Preview,
        capture_epoch: u64,
    ) -> Option<Self> {
        let revision = detail["revision"].as_str()?;
        if target.id().is_empty()
            || detail["id"].as_str()? != target.id()
            || detail["kind"] != "ImageClipItem"
            || revision.is_empty()
        {
            return None;
        }
        Some(Self {
            target: target.clone(),
            generation,
            revision: revision.to_owned(),
            digest: raster.annotation_digest.clone()?,
            capture_epoch,
        })
    }

    fn verify_image(&self, (bytes, digest): (Vec<u8>, Option<String>)) -> Result<Vec<u8>, String> {
        // The worker computed both digests from the actual encoded bytes.
        if bytes.is_empty() || digest.as_ref() != Some(&self.digest) {
            return Err(stale());
        }
        Ok(bytes)
    }

    pub(super) fn control_id(&self) -> gpui::SharedString {
        format!("editor-annotate-{}-{}", self.generation, self.capture_epoch).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, ImageFormat};
    use std::io::Cursor;

    fn encoded(format: ImageFormat, width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(width, height)
            .write_to(&mut bytes, format)
            .unwrap();
        bytes.into_inner()
    }

    fn preview(bytes: &[u8]) -> image_preview::Preview {
        image_preview::Preview::from_editor(bytes, Some(cliphost_core::model::sha256_hex(bytes)))
            .unwrap()
    }

    #[test]
    fn macos_editor_image_requires_displayed_bytes_and_target() {
        let bytes = encoded(ImageFormat::Png, 3, 2);
        let raster = preview(&bytes);
        let detail = json!({"kind":"ImageClipItem","id":"same","revision":"v1"});
        let history = EditorTarget::History("same".into());
        let favorite = EditorTarget::Favorite("same".into());
        let original = Annotation::new(&history, 1, &detail, &raster, 5).unwrap();
        assert_ne!(Annotation::new(&favorite, 1, &detail, &raster, 5).unwrap(), original);
        let changed = json!({"kind":"ImageClipItem","id":"same","revision":"v2"});
        assert_ne!(Annotation::new(&history, 1, &changed, &raster, 5).unwrap(), original);
        for (generation, epoch) in [(2, 5), (1, 9)] {
            let replacement = Annotation::new(&history, generation, &detail, &raster, epoch).unwrap();
            assert_ne!(replacement.control_id(), original.control_id());
        }
        let notice = image_preview::Preview::from_notice(&bytes).unwrap();
        assert!(Annotation::new(&history, 1, &detail, &notice, 5).is_none());
        let isolated = image_preview::Preview::from_editor(&bytes, None).unwrap();
        assert!(Annotation::new(&history, 1, &detail, &isolated, 5).is_none());
        let other = encoded(ImageFormat::Png, 2, 3);
        let digest = preview(&other).annotation_digest;
        assert!(original.verify_image((other, digest)).is_err());
        assert!(original.verify_image((bytes.clone(), None)).is_err());
        assert_eq!(original.verify_image((bytes.clone(), raster.annotation_digest)).unwrap(), bytes);
    }

    #[test]
    fn macos_editor_image_orients_stills_and_keeps_animation_read_only() {
        let mut jpeg = encoded(ImageFormat::Jpeg, 5, 3);
        let tag = b"\xff\xe1\0\x22Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
        jpeg.splice(2..2, tag.iter().copied());
        assert_eq!(preview(&jpeg).dimensions, (3, 5));
        let mut gif = Vec::new();
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut gif);
            for red in [0, 255] {
                let pixels = image::RgbaImage::from_pixel(3, 2, image::Rgba([red, 0, 0, 255]));
                encoder.encode_frame(image::Frame::new(pixels)).unwrap();
            }
        }
        assert!(preview(&gif).annotation_digest.is_none());
        let long = preview(&encoded(ImageFormat::Png, 1, 32_769));
        assert_eq!(long.dimensions, (1, 32_769));
        assert!(long.annotation_digest.is_none());
        assert!(image_preview::Preview::from_editor(b"bad", None).is_none());
    }
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
pub(super) fn load(
    host: &HostState,
    target: &EditorTarget,
    detail: &Value,
    session: &str,
) -> Option<Arc<image_preview::Preview>> {
    let (bytes, digest) = host
        .macos_editor_image(
            target.id(),
            target.is_favorite(),
            detail["revision"].as_str()?,
            session,
        )
        .ok()?;
    image_preview::Preview::from_editor(&bytes, digest).map(Arc::new)
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
impl EditorWindow {
    pub(super) fn annotation_source(&self) -> Option<Annotation> {
        let epoch = crate::macos_capture_feature::epoch();
        if !self.can_annotate
            || !self.host.capture_enabled()
            || !crate::macos_capture_feature::current(epoch)
        {
            return None;
        }
        Annotation::new(
            &self.target,
            self.generation,
            self.detail.as_ref()?,
            self.raster.as_deref()?,
            epoch,
        )
    }

    fn annotation_ready(&self, shown: &Annotation, window: &Window, cx: &App) -> bool {
        window.is_window_active()
            && !self.props_open
            && !self.released
            && !self.loading
            && !self.saving
            && self.leave.is_none()
            && !self.composing(cx)
            && self.annotation_source().as_ref() == Some(shown)
    }

    pub(super) fn annotate_macos_image(
        &mut self,
        shown: &Annotation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.annotation_ready(shown, window, cx) {
            return;
        }
        let Some(session) = self.lease.as_ref().map(|lease| lease.session.clone()) else {
            return;
        };
        let presentation = self.host.native_clipboard_presentation_stamp();
        if !self.host.editor_image_session_current(&session, presentation) {
            self.annotation_error = Some(stale());
            cx.notify();
            return;
        }
        let Some(request) = self.pending_tool.begin() else {
            return;
        };
        let shown = shown.clone();
        let host = self.host.clone();
        self.annotation_error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let guard = request.clone();
            let source = shown.clone();
            let worker_session = session.clone();
            let prepared = cx
                .background_executor()
                .spawn(async move {
                    if !guard.is_active()
                        || !crate::macos_capture_feature::current(source.capture_epoch)
                        || !host.editor_image_session_current(&worker_session, presentation)
                    {
                        return Err(stale());
                    }
                    // Recheck the record and bytes independently. A favorite file
                    // can be replaced in place without modifying the database.
                    let (result, page) = host.macos_history_page(|| {
                        host.macos_editor_image(
                            source.target.id(),
                            source.target.is_favorite(),
                            &source.revision,
                            &worker_session,
                        )
                    });
                    let bytes = source.verify_image(result?)?;
                    Ok((bytes, page.ok_or_else(stale)?))
                })
                .await;
            let ready = this.update_in(cx, |this, window, cx| {
                let active = this.pending_tool.complete(&request);
                cx.notify();
                if active != Some(true)
                    || this.released
                    || this.generation != shown.generation
                    || this.target != shown.target
                {
                    return None;
                }
                match prepared {
                    Ok((bytes, page))
                        if this.annotation_ready(&shown, window, cx)
                            && this.host.editor_image_session_current(&session, presentation)
                            && page.current(&this.host) =>
                    {
                        Some(bytes)
                    }
                    Ok(_) => {
                        this.annotation_error = Some(stale());
                        None
                    }
                    Err(error) => {
                        this.annotation_error = Some(error);
                        None
                    }
                }
            });
            // AppKit can activate a new window. Keep the entity and window
            // borrows above out of that call, with no intervening await.
            if let Ok(Some(bytes)) = ready {
                if let Err(error) = rustshot::macos_editor::edit(&bytes, None) {
                    let _ = this.update(cx, |this, cx| {
                        if this.annotation_source().as_ref() == Some(&shown) && !this.released {
                            this.annotation_error = Some(error.to_string());
                            cx.notify();
                        }
                    });
                }
            }
        })
        .detach();
    }
}
