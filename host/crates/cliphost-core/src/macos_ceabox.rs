//! Return and Copy never start an external app or send keyboard events.
//! An explicit paste back requires a separate, one-shot list destination.
use super::*;
use crate::clipboard_payload::{pasteboard_version, PreparedClipboard};

#[derive(Clone, Debug)]
pub(super) struct Accepted {
    target: CeaBoxExecutionTarget,
    revision: [u8; 32],
    folder: bool,
    board: Option<i64>,
}

enum Source {
    History(ClipRecord),
    Favorite(FavorRecord),
}

fn changed() -> String {
    tr(
        "搜索结果已变化，请重新搜索。",
        "The result changed. Search again.",
    )
    .into()
}

fn supported(kind: ClipKind) -> bool {
    matches!(
        kind,
        ClipKind::TextClipItem
            | ClipKind::HtmlClipItem
            | ClipKind::LinkClipItem
            | ClipKind::QQRichTextItem
            | ClipKind::FileClipItem
            | ClipKind::ImageClipItem
    )
}

impl Accepted {
    fn current(
        &self,
        host: &HostState,
        request: &NativeCeaBoxExecuteRequest,
    ) -> Result<(), String> {
        host.verify_ceabox_request(request)?;
        let inner = host.inner.lock();
        if !inner.ceabox.source.includes(self.target.source) {
            return Err(RETIRED.into());
        }
        if self.target.source == CeaBoxSource::Clipboard
            && (inner.deferred_hidden.lock().contains(&self.target.id)
                || inner
                    .pending_clear
                    .as_ref()
                    .is_some_and(|clear| clear.ids.contains(&self.target.id)))
        {
            return Err(changed());
        }
        Ok(())
    }

    fn read(
        &self,
        host: &HostState,
        request: &NativeCeaBoxExecuteRequest,
    ) -> Result<Source, String> {
        self.current(host, request)?;
        let store = host.store();
        let id = &self.target.id;
        let item = match self.target.source {
            CeaBoxSource::Clipboard => {
                let record = store.lock().get_clip(id).map_err(|_| changed())?;
                self.current(host, request)?;
                if self.folder
                    || !supported(record.kind)
                    || record.id != *id
                    || ceabox::clip_revision(&record) != Some(self.revision)
                {
                    return Err(changed());
                }
                Source::History(record)
            }
            CeaBoxSource::Favorite => {
                let record = store.lock().get_favor(id).map_err(|_| changed())?;
                self.current(host, request)?;
                let folder = record.is_folder || record.kind == ClipKind::FavoriteClipItem;
                if folder != self.folder
                    || (!folder && !supported(record.kind))
                    || record.id != *id
                    || ceabox::revision(&record) != Some(self.revision)
                {
                    return Err(changed());
                }
                Source::Favorite(record)
            }
            CeaBoxSource::All => return Err(changed()),
        };
        self.current(host, request)?;
        Ok(item)
    }

    fn project(&self, host: &HostState, source: Source) -> Result<ClipRecord, String> {
        let item = match source {
            Source::History(item) => host.project_output_clip(&item)?,
            Source::Favorite(item) => {
                let projected = host
                    .store()
                    .lock()
                    .core_io_favor(&item)
                    .map_err(|_| changed())?;
                favor_as_clip(&projected)?
            }
        };
        crate::clipboard_payload::require_output_projection(&item)?;
        Ok(item)
    }

    fn publish(
        &self,
        host: &HostState,
        request: &NativeCeaBoxExecuteRequest,
        version: i64,
        prepared: PreparedClipboard,
        paths: &[String],
        handles: &[std::fs::File],
    ) -> Result<(), String> {
        if paths.len() != handles.len() || self.folder {
            return Err(changed());
        }
        let _operation = host.clipboard_operation.try_lock().ok_or_else(|| {
            tr(
                "剪贴板正忙，请稍后重试。",
                "Clipboard busy. Try again shortly.",
            )
            .to_owned()
        })?;
        host.begin_ceabox_effect(request)?;
        prepared.write_macos_if_unchanged(version, || {
            // The Cocoa representations have been built. Recheck the saved
            // row and the live file identities before committing any of them.
            self.read(host, request)?;
            for (path, handle) in paths.iter().zip(handles) {
                macos_local_paths::verify_pin(path, handle).map_err(|_| changed())?;
            }
            self.current(host, request)
        })?;
        Ok(())
    }
}

impl HostState {
    // Compete for the same one-shot ticket as Enter/Copy. A failed paste
    // cannot replay its ticket through the copy path, or vice versa.
    pub(in crate::host) fn claim_search_paste(
        &self,
        request: &NativeCeaBoxExecuteRequest,
        version: i64,
    ) -> Result<(String, bool, [u8; 32]), String> {
        let row = request.macos_result.as_ref().ok_or(RETIRED)?;
        let mut inner = self.inner.lock();
        if request.owner != Arc::as_ptr(&self.inner) as usize
            || !request_matches(&inner.ceabox, request)
            || inner.ceabox.execution_claimed
            || !inner.ceabox.source.includes(row.target.source)
            || row.folder
            || version < 0
            || row.board != Some(version)
        {
            return Err(RETIRED.into());
        }
        inner.ceabox.execution_claimed = true;
        Ok((
            row.target.id.clone(),
            row.target.source == CeaBoxSource::Favorite,
            row.revision,
        ))
    }

    pub(in crate::host) fn search_paste_current(
        &self,
        inner: &HostInner,
        request: &NativeCeaBoxExecuteRequest,
    ) -> bool {
        request.owner == Arc::as_ptr(&self.inner) as usize
            && request_matches(&inner.ceabox, request)
            && inner.ceabox.execution_claimed
    }

    #[cfg(test)]
    pub(in crate::host) fn search_paste_fixture(
        &self,
        item: &ceabox::CeaBoxItem,
        version: i64,
    ) -> NativeCeaBoxExecuteRequest {
        let mut request = self.capture_macos_ceabox_execute(item).unwrap();
        let row = request.macos_result.as_mut().unwrap();
        assert!(row.board.is_none()); // headless fixture, never sample the general board
        row.board = Some(version);
        request
    }

    /// Called on the UI thread before dispatch. Bind the source, row and full
    /// pasteboard change count here, never after the asynchronous store read.
    pub fn capture_macos_ceabox_execute(
        &self,
        item: &ceabox::CeaBoxItem,
    ) -> Result<NativeCeaBoxExecuteRequest, String> {
        if item.id.trim().is_empty()
            || item.target.id != item.id
            || item.target.source != item.source
            || item.source == CeaBoxSource::All
        {
            return Err(changed());
        }
        let folder = item.is_folder || item.kind == ClipKind::FavoriteClipItem.as_str();
        if (folder && item.source != CeaBoxSource::Favorite)
            || (!folder
                && !matches!(
                    item.kind.as_str(),
                    "TextClipItem"
                        | "HtmlClipItem"
                        | "QQRichTextItem"
                        | "ImageClipItem"
                        | "LinkClipItem"
                        | "FileClipItem"
                ))
        {
            return Err(changed());
        }
        let revision = item.macos_revision.ok_or_else(changed)?;
        let mut request = self.capture_native_ceabox_execute()?;
        let accepted = Accepted {
            target: item.target.clone(),
            revision,
            folder,
            board: if folder { None } else { pasteboard_version() },
        };
        accepted.current(self, &request)?;
        request.macos_result = Some(accepted);
        Ok(request)
    }

    pub(super) fn execute_macos_ceabox(
        &self,
        request: &NativeCeaBoxExecuteRequest,
        target: &CeaBoxExecutionTarget,
    ) -> Result<Value, String> {
        let accepted = request
            .macos_result
            .as_ref()
            .filter(|row| &row.target == target)
            .ok_or(RETIRED)?;
        let source = accepted.read(self, request)?;
        if accepted.folder {
            let route = open_favorites_web_route(Some(&target.id), None);
            self.begin_ceabox_effect(request)?;
            accepted.current(self, request)?;
            self.show_web_route(&route);
            return Ok(json!({"ok":true, "openedFolder":true}));
        }
        self.require_external_effects("copy search result")?;
        let version = accepted
            .board
            .ok_or_else(|| tr("剪贴板暂不可用。", "The clipboard is unavailable.").to_owned())?;
        let record = accepted.project(self, source)?;
        let paths = if record.kind == ClipKind::FileClipItem {
            record.file_paths.as_slice()
        } else {
            &[]
        };
        let handles = if record.kind == ClipKind::FileClipItem {
            macos_local_paths::pin_paths(paths, None)?
        } else {
            vec![]
        };
        let digest =
            (target.source == CeaBoxSource::Clipboard).then_some(record.content_hash.as_str());
        let prepared = self.prepare_macos_record(&record, digest)?;
        accepted.publish(self, request, version, prepared, paths, &handles)?;
        if target.source == CeaBoxSource::Clipboard {
            self.touch_clip_usage(&target.id);
        } else {
            self.touch_favor_usage(&target.id);
        }
        Ok(json!({"ok":true, "copied":true}))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::fixture;
    use super::*;
    use crate::clipboard_payload::private_search_record;

    fn selected(host: &HostState, source: CeaBoxSource) -> ceabox::CeaBoxItem {
        host.ceabox_search("项目", source, 0, 20)
            .unwrap()
            .items
            .into_iter()
            .next()
            .unwrap()
    }

    #[test]
    fn macos_ceabox_search_binds_rich_content_and_private_pasteboard_version() {
        let f = fixture();
        let host = &f.host;
        let mut clip = ClipRecord::new_text("项目", "fixture");
        clip.kind = ClipKind::HtmlClipItem;
        clip.html_data = Some("<b>项目</b>".into());
        host.store().lock().insert_clip(&clip, true).unwrap();
        let item = selected(host, CeaBoxSource::Clipboard);
        let wire = serde_json::to_value(&item).unwrap();
        assert!(wire.get("macosRevision").is_none());
        let unbound = serde_json::from_value(wire).unwrap();
        assert!(host.capture_macos_ceabox_execute(&unbound).is_err());
        let request = host.capture_macos_ceabox_execute(&item).unwrap();
        let accepted = request.macos_result.as_ref().unwrap();
        assert!(accepted.board.is_none());
        let copy = accepted
            .project(host, accepted.read(host, &request).unwrap())
            .unwrap();
        assert_eq!(copy.html_data, clip.html_data);
        let (payload, version) = private_search_record(&copy).unwrap();
        assert!(accepted
            .publish(host, &request, version + (1i64 << 32), payload, &[], &[])
            .is_err());
        let (payload, version) = private_search_record(&copy).unwrap();
        accepted
            .publish(host, &request, version, payload, &[], &[])
            .unwrap();
        host.touch_clip_usage(&clip.id);
        assert!(accepted.read(host, &request).is_ok());

        // Same ID and same text in the result list, different HTML.
        let (payload, version) = private_search_record(&copy).unwrap();
        let mut edited = host.store().lock().get_clip(&clip.id).unwrap();
        edited.html_data = Some("<i>项目</i>".into());
        host.store().lock().save_clip(&edited).unwrap();
        assert!(accepted
            .publish(host, &request, version, payload, &[], &[])
            .is_err());
        assert!(accepted.read(host, &request).is_err());
    }

    #[test]
    fn macos_ceabox_ignores_hidden_rows_commands_and_changed_selection() {
        let f = fixture();
        let host = &f.host;
        let mut clip = ClipRecord::new_text("项目", "fixture");
        host.store().lock().insert_clip(&clip, true).unwrap();
        let item = selected(host, CeaBoxSource::Clipboard);
        let request = host.capture_macos_ceabox_execute(&item).unwrap();
        let accepted = request.macos_result.as_ref().unwrap();
        let (payload, version) = private_search_record(&clip).unwrap();
        host.inner
            .lock()
            .deferred_hidden
            .lock()
            .insert(clip.id.clone());
        assert!(accepted
            .publish(host, &request, version, payload, &[], &[])
            .is_err());
        host.inner.lock().deferred_hidden.lock().remove(&clip.id);
        host.ceabox_set_source(CeaBoxSource::Favorite);
        assert!(host.capture_macos_ceabox_execute(&item).is_err());
        assert!(accepted.read(host, &request).is_err());
        for kind in [
            ClipKind::StepClipItem,
            ClipKind::ActionClipItem,
            ClipKind::CmdClipItem,
        ] {
            clip.kind = kind;
            let action = FavorRecord::from_clip(&clip, None);
            assert!(host
                .capture_macos_ceabox_execute(&ceabox::favor_item(&action, String::new()))
                .is_err());
        }
    }

    #[test]
    fn macos_ceabox_folder_uses_the_favorites_route_and_rejects_replay() {
        let f = fixture();
        let host = &f.host;
        let mut folder = FavorRecord::from_clip(&ClipRecord::new_text("项目", ""), None);
        folder.id = "folder 1".into();
        folder.name = "项目".into();
        folder.is_folder = true;
        host.store().lock().insert_favor(&folder).unwrap();
        let item = selected(host, CeaBoxSource::Favorite);
        let request = host.capture_macos_ceabox_execute(&item).unwrap();
        let mut replaced = item.target.clone();
        replaced.id = "another".into();
        assert!(host.execute_native_ceabox(&request, &replaced).is_err());
        assert!(host.ceabox_native_snapshot().visible);
        assert!(host.take_pending_nav("clipboard").is_none());
        for pinned in [true, false] {
            host.ceabox_set_pinned(pinned);
            let request = host.capture_macos_ceabox_execute(&item).unwrap();
            let reply = host.execute_native_ceabox(&request, &item.target).unwrap();
            assert_eq!(reply["openedFolder"], true);
            assert_eq!(
                host.take_pending_nav("clipboard").as_deref(),
                Some("/favorites?parentId=folder%201")
            );
            assert_eq!(host.ceabox_native_snapshot().visible, pinned);
            assert!(host.execute_native_ceabox(&request, &item.target).is_err());
            assert!(host.take_pending_nav("clipboard").is_none());
        }
    }

    #[test]
    fn macos_ceabox_favorite_links_are_copy_payloads_and_never_shell_commands() {
        let f = fixture();
        let host = &f.host;
        let mut link = ClipRecord::new_text("https://example.invalid/path", "");
        link.kind = ClipKind::LinkClipItem;
        let mut favorite = FavorRecord::from_clip(&link, None);
        favorite.name = "项目".into();
        host.store().lock().insert_favor(&favorite).unwrap();
        host.set_shell_open_runner(|_| panic!("a search copy must not open a URL"));
        let item = selected(host, CeaBoxSource::Favorite);
        let request = host.capture_macos_ceabox_execute(&item).unwrap();
        let accepted = request.macos_result.as_ref().unwrap();
        let copy = accepted
            .project(host, accepted.read(host, &request).unwrap())
            .unwrap();
        assert_eq!(copy.body_text, link.body_text);
        let (payload, version) = private_search_record(&copy).unwrap();
        accepted
            .publish(host, &request, version, payload, &[], &[])
            .unwrap();
        // Real publication is unavailable in an isolated test instance.
        assert!(host.execute_native_ceabox(&request, &item.target).is_err());
        assert!(host.ceabox_native_snapshot().visible);
    }
}
