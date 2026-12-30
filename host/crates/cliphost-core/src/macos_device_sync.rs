//! The persisted preferences belong to the paired device protocol. Only the
//! native Mac settings action may opt this monitoring session into that protocol.
use super::{ClipboardSnapshot, DeviceState, SyncRuntime};
use crate::model::{ClipKind, ClipRecord};
use std::collections::HashMap;

pub(crate) struct MacSyncSession {
    session: fn() -> Option<u64>,
    grant: Option<(u64, i64)>,
    peers: HashMap<String, String>,
}

impl MacSyncSession {
    pub(crate) fn new(session: fn() -> Option<u64>) -> Self {
        Self { session, grant: None, peers: HashMap::new() }
    }

    pub(crate) fn active(&self) -> bool {
        self.grant.is_some_and(|(epoch, _)| (self.session)() == Some(epoch))
    }

    pub(crate) fn expired(&self) -> bool {
        self.grant.is_some() && !self.active()
    }

    /// A slow decode begun while a type was disabled must stay local.
    pub(crate) fn advance_baseline(&mut self, version: i64) {
        if let Some((_, baseline)) = &mut self.grant {
            *baseline = (*baseline).max(version);
        }
    }

    pub(crate) fn accepts_peer(&self, id: &str, token_hash: Option<&str>) -> bool {
        self.peers.get(id).is_some_and(|saved| Some(saved.as_str()) == token_hash)
    }

    pub(super) fn includes(&self, id: &str) -> bool {
        self.peers.contains_key(id)
    }

    pub(super) fn allows(&self, epoch: Option<u64>, version: i64) -> bool {
        self.grant.is_some_and(|(granted, baseline)| {
            Some(granted) == epoch && version > baseline && self.active()
        })
    }
}

impl DeviceState {
    pub(crate) fn revoke_macos_sync(&mut self) -> bool {
        let Some(session) = &mut self.macos else { return false };
        // Invalidate a concurrent enable even while it is waiting for AppKit.
        let changed = session.grant.take().is_some();
        session.peers.clear();
        self.native_sequence = None;
        self.invalidate();
        changed
    }

    pub(crate) fn grant_macos_sync(
        &mut self,
        epoch: u64,
        baseline: i64,
        monitoring: bool,
        masked: bool,
        lan: bool,
        mut peers: HashMap<String, String>,
    ) -> Result<(), String> {
        use crate::i18n::tr;
        let session = self.macos.as_mut().ok_or("No macOS device session.")?;
        if !monitoring || (session.session)() != Some(epoch) || baseline < 0 {
            return Err(tr("请先开启剪贴板记录。", "Start clipboard history first.").into());
        }
        if masked {
            return Err(tr("隐藏敏感文字时无法开启同步。", "Sync is unavailable while sensitive text is masked.").into());
        }
        if !lan {
            return Err(tr("请先开启局域网互传。", "Enable LAN sharing first.").into());
        }
        peers.retain(|id, _| self.durable.peers.contains_key(id) || self.account_peers.contains(id));
        if peers.is_empty() {
            return Err(tr("请先配对信任的设备。", "Pair a trusted device first.").into());
        }
        session.grant = Some((epoch, baseline));
        session.peers = peers;
        self.native_sequence = Some(baseline);
        self.invalidate();
        Ok(())
    }
}

/// Only the visible body of a locally accepted record is eligible. In
/// particular, Finder URLs, CF_HTML, app metadata and commands stay local.
pub(crate) fn text_snapshot(item: Option<&ClipRecord>) -> ClipboardSnapshot {
    let text = item
        .filter(|row| matches!(row.kind, ClipKind::TextClipItem | ClipKind::HtmlClipItem | ClipKind::LinkClipItem))
        .filter(|row| row.file_paths.is_empty() && row.image_path.is_none())
        .and_then(|row| row.body_text.as_ref())
        .filter(|text| !text.is_empty() && !text.contains('\0') && text.len() <= crate::clipboard_sync::MAX_TEXT_BYTES)
        .cloned();
    ClipboardSnapshot { text, ..Default::default() }
}

impl SyncRuntime {
    /// Never fan out the Mac history stream to other sync backends.
    pub(crate) fn observe_macos_device_copy(
        &self,
        epoch: u64,
        version: i64,
        snapshot: &ClipboardSnapshot,
    ) {
        let result = self.devices.observe_copy(self, version, snapshot, Some(epoch));
        let mut state = self.devices.state.lock();
        match result {
            Ok(()) => { state.errors.remove("capture"); }
            Err(error) => { state.errors.insert("capture".into(), error); }
        }
    }
}
