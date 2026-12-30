//! Mac text actions are pure until an explicit copy or paste of the preview.
//! The manager uses the existing positional IDs and token-checked writes.
use super::*;
use crate::{text_actions as actions, text_actions::macos as local, text_actions_ui as ui};
use local::Rule;

fn stale() -> String {
    tr(
        "原记录、规则或窗口已变化，请重新选择。",
        "The selection, rule or window changed. Please select again.",
    )
    .into()
}

fn save_error() -> String {
    tr(
        "无法保存文本操作，请刷新列表后重试。",
        "Unable to save text actions. Refresh and try again.",
    )
    .into()
}

#[cfg(target_os = "macos")]
fn board_changed() -> String {
    tr(
        "剪贴板不可用或已更新，已取消复制。",
        "Clipboard unavailable or changed. Copy cancelled.",
    )
    .into()
}

impl HostState {
    pub fn macos_text_action_list(&self) -> Value {
        let actions = self.inner.lock().text_actions.clone();
        local::list(&actions)
    }

    /// An editor draft has no clipboard or record access.
    pub fn macos_text_action_sample(&self, params: &Value) -> Result<Value, String> {
        let action = params
            .get("action")
            .filter(|v| v.is_object())
            .ok_or_else(local::invalid)?;
        let input = match params.get("input") {
            None => "",
            Some(v) => v.as_str().ok_or_else(local::invalid)?,
        };
        let rule = match Rule::parse(action) {
            Ok(rule) => rule,
            Err(reason) => {
                let input_needed = ui::action_kind(action) != Some("Send");
                return Ok(json!({"inputNeeded":input_needed,"supported":false,
                "unsupportedReason":reason,"error":null,"output":""}));
            }
        };
        let input_needed = rule.needs_input();
        Ok(match rule.apply(input) {
            Ok(output) => json!({"inputNeeded":input_needed,"supported":true,
                "unsupportedReason":null,"error":null,"output":output}),
            Err(error) => json!({"inputNeeded":input_needed,"supported":true,
                "unsupportedReason":null,"error":error,"output":""}),
        })
    }

    // Reject a stale or unsupported editor target before entering the shared
    // save path. That path checks the same token again under settings_operation.
    fn check_macos_rule_target(&self, params: &Value) -> Result<(), String> {
        let id = params["id"].as_str().ok_or_else(stale)?;
        let token = ui::expected_rule_token(params)?.ok_or_else(stale)?;
        let action = self.text_action_snapshot_checked(id, token)?;
        Rule::parse(&action)?;
        Ok(())
    }

    pub fn macos_text_action_upsert(&self, params: &Value) -> Result<Value, String> {
        if params["id"].is_null() {
            if ui::expected_rule_token(params)?.is_some() {
                return Err(stale());
            }
        } else {
            self.check_macos_rule_target(params)?;
        }
        Rule::parse(params)?;
        let mut canonical;
        let params = if ui::action_kind(params) == Some("ZExpression") {
            canonical = params.clone();
            local::canonicalize_expression(&mut canonical);
            &canonical
        } else {
            params
        };
        let mut draft = Vec::new();
        // Verify what the shared normalizer will actually persist, including
        // the default flags for legacy replacement actions.
        let mut create = params.clone();
        let fields = create.as_object_mut().ok_or_else(local::invalid)?;
        fields.remove("id");
        fields.remove("expectedRuleToken");
        actions::upsert(&mut draft, &create).map_err(|_| local::invalid())?;
        Rule::parse(&draft[0])?;
        let result = self.text_action_upsert(params).map_err(|_| save_error())?;
        Ok(manager_result(result))
    }

    pub fn macos_text_action_delete(&self, params: &Value) -> Result<Value, String> {
        self.check_macos_rule_target(params)?;
        self.text_action_delete(params).map_err(|_| save_error())
    }

    pub fn macos_text_action_set_common(&self, params: &Value) -> Result<Value, String> {
        self.check_macos_rule_target(params)?;
        let result = self
            .text_action_set_common(params)
            .map_err(|_| save_error())?;
        Ok(manager_result(result))
    }
}

fn manager_result(mut dto: Value) -> Value {
    local::localize(&mut dto);
    dto["supported"] = json!(true);
    dto["unsupportedReason"] = Value::Null;
    dto["builtin"] = json!(false);
    dto
}

/// Private, non-cloneable receipt. Neither the selected text nor the output can
/// be swapped by the panel between rendering and confirmation.
pub struct MacTextPreview {
    _presentation: NativeRevealRequest,
    request: NativeClipboardActionRequest,
    ids: Vec<String>,
    favorite: bool,
    revision: blake3::Hash,
    rule_id: String,
    rule_token: String,
    version: i64,
    paste_settings: (bool, bool, bool, u64, u64),
    input: String,
    output: String,
}

impl MacTextPreview {
    fn paste_settings(inner: &HostInner) -> (bool, bool, bool, u64, u64) {
        (
            inner.config.standard_paste,
            inner.config.paste_with_new_line,
            inner.config.plain_text_paste_by_default,
            inner.fifo_generation,
            inner.qp.cancel_generation,
        )
    }

    pub(super) fn paste_current(&self, host: &HostState, inner: &HostInner) -> bool {
        self.paste_settings == Self::paste_settings(inner) && self.check(host, inner).is_ok()
    }

    /// The panel never supplies a result, rule, version or replacement IDs.
    /// Re-evaluate the checked rule off the UI thread before handing the
    /// original reveal hold to the one-shot list delivery.
    pub(super) fn paste_source(
        &self,
        host: &HostState,
    ) -> Result<(Vec<String>, bool, blake3::Hash, i64), String> {
        if self.output.is_empty() || self.output.contains('\0') || self.version < 0 {
            return Err(stale());
        }
        self.verify(host)?;
        let action = self.check(host, &host.inner.lock())?.into_owned();
        if Rule::parse(&action)?.apply(&self.input)? != self.output {
            return Err(stale());
        }
        Ok((self.ids.clone(), self.favorite, self.revision, self.version))
    }

    pub fn input(&self) -> &str {
        &self.input
    }
    pub fn output(&self) -> &str {
        &self.output
    }

    fn check<'a>(
        &self,
        host: &HostState,
        inner: &'a HostInner,
    ) -> Result<std::borrow::Cow<'a, Value>, String> {
        host.verify_native_clipboard_action_locked(inner, &self.request)
            .map_err(|_| stale())?;
        if self.favorite {
            // The history sidebar can show one favorite on /clipboard.
            if !is_clipboard_chrome_route(&inner.ui.clipboard_route)
                && !inner
                    .ui
                    .clipboard_route
                    .strip_prefix("/favorites")
                    .is_some_and(|tail| tail.is_empty() || tail.starts_with(['/', '?', '#']))
            {
                return Err(stale());
            }
        } else {
            if !is_clipboard_chrome_route(&inner.ui.clipboard_route) {
                return Err(stale());
            }
            let hidden = inner.deferred_hidden.try_lock().ok_or_else(stale)?;
            if self.ids.iter().any(|id| {
                hidden.contains(id)
                    || inner
                        .pending_clear
                        .as_ref()
                        .is_some_and(|clear| clear.ids.contains(id))
            }) {
                return Err(stale());
            }
        }
        if let Some(rule) = local::builtin(&self.rule_id) {
            if ui::rule_token(&rule) != self.rule_token {
                return Err(stale());
            }
            Ok(std::borrow::Cow::Owned(rule))
        } else {
            ui::checked_action(&inner.text_actions, &self.rule_id, &self.rule_token)
                .map(std::borrow::Cow::Borrowed)
                .map_err(|_| stale())
        }
    }

    // Hash the complete records, including the storage revision omitted by
    // serde. Do not fetch linked resources or project command-like items.
    fn read(&self, db: &AppStore) -> Result<(String, blake3::Hash), String> {
        let mut hash = blake3::Hasher::new();
        let mut input = String::new();
        for id in &self.ids {
            let (kind, body, html) = if self.favorite {
                let row = db.get_favor(id).map_err(|_| stale())?;
                if row.id != *id || row.is_folder || !row.kind.is_text_like() {
                    return Err(stale());
                }
                serde_json::to_writer(&mut hash, &(&row, &row.storage_revision))
                    .map_err(|_| stale())?;
                (row.kind, row.body_text, row.html_data)
            } else {
                let row = db.get_clip(id).map_err(|_| stale())?;
                if row.id != *id || !row.kind.is_text_like() {
                    return Err(stale());
                }
                serde_json::to_writer(&mut hash, &(&row, &row.storage_revision))
                    .map_err(|_| stale())?;
                (row.kind, row.body_text, row.html_data)
            };
            let body = match body.filter(|s| !s.is_empty()) {
                Some(text) => text,
                None if matches!(kind, ClipKind::HtmlClipItem | ClipKind::QQRichTextItem) => {
                    let html = html.ok_or_else(stale)?;
                    if html.len() > local::LIMIT {
                        return Err(local::too_large());
                    }
                    crate::clipboard::macos_rich::html_text(&html).ok_or_else(stale)?
                }
                _ => return Err(stale()),
            };
            if body.is_empty() || body.contains('\0') {
                return Err(stale());
            }
            if !input.is_empty() {
                input.push('\n');
            }
            if input.len() + body.len() > local::LIMIT {
                return Err(local::too_large());
            }
            input.push_str(&body);
        }
        Ok((input, hash.finalize()))
    }

    fn verify(&self, host: &HostState) -> Result<(), String> {
        let store = host.inner.try_lock().ok_or_else(stale)?.store.clone();
        let db = store.try_lock().ok_or_else(stale)?;
        let (input, revision) = self.read(&db)?;
        if revision != self.revision || input != self.input {
            return Err(stale());
        }
        // Never wait for the UI lock while holding the store.
        let inner = host.inner.try_lock().ok_or_else(stale)?;
        self.check(host, &inner)?;
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn publish(
        self,
        host: &HostState,
        payload: crate::clipboard_payload::PreparedClipboard,
    ) -> Result<(), String> {
        let _clipboard = host
            .clipboard_operation
            .try_lock()
            .ok_or_else(board_changed)?;
        let _settings = host.settings_operation.try_lock().ok_or_else(stale)?;
        payload.write_macos_if_unchanged(self.version, || self.verify(host))?;
        Ok(())
    }
}

impl HostState {
    #[cfg(target_os = "macos")]
    pub fn macos_text_action_preview(
        &self,
        ids: &[String],
        favorite: bool,
        rule_id: &str,
        rule_token: &str,
        version: i64,
        request: &NativeClipboardActionRequest,
    ) -> Result<MacTextPreview, String> {
        self.require_external_effects("text actions")
            .map_err(|_| board_changed())?;
        if Self::macos_quick_version() != Some(version) {
            return Err(board_changed());
        }
        let preview =
            self.prepare_macos_text_action(ids, favorite, rule_id, rule_token, version, request)?;
        if Self::macos_quick_version() != Some(version) {
            return Err(board_changed());
        }
        Ok(preview)
    }

    pub(super) fn prepare_macos_text_action(
        &self,
        ids: &[String],
        favorite: bool,
        rule_id: &str,
        rule_token: &str,
        version: i64,
        request: &NativeClipboardActionRequest,
    ) -> Result<MacTextPreview, String> {
        if ids.is_empty()
            || ids.len() > 50
            || favorite && ids.len() != 1
            || ids.iter().any(|id| id.trim().is_empty())
            || ids.iter().collect::<HashSet<_>>().len() != ids.len()
        {
            return Err(tr(
                "请选择 1 到 50 条文字历史或一条文字收藏。",
                "Select 1–50 text history entries or a single text favorite.",
            )
            .into());
        }
        let mut preview = MacTextPreview {
            _presentation: self.hold_native_reveal(request.clone(), None)?,
            request: request.clone(),
            ids: ids.to_vec(),
            favorite,
            revision: blake3::hash(&[]),
            rule_id: rule_id.into(),
            rule_token: rule_token.into(),
            version,
            paste_settings: MacTextPreview::paste_settings(&self.inner.lock()),
            input: String::new(),
            output: String::new(),
        };
        let action = preview.check(self, &self.inner.lock())?.into_owned();
        let rule = Rule::parse(&action)?;
        (preview.input, preview.revision) = preview.read(&self.store().lock())?;
        preview.output = rule.apply(&preview.input)?;
        preview.check(self, &self.inner.lock())?;
        Ok(preview)
    }

    #[cfg(target_os = "macos")]
    pub fn macos_text_action_copy(&self, preview: MacTextPreview) -> Result<(), String> {
        self.require_external_effects("copy text action")
            .map_err(|_| board_changed())?;
        if preview.output.is_empty() {
            return Err(tr(
                "结果为空，未更改剪贴板。",
                "Empty result. Clipboard unchanged.",
            )
            .into());
        }
        if Self::macos_quick_version() != Some(preview.version) {
            return Err(board_changed());
        }
        preview.check(self, &self.inner.lock())?;
        let payload = crate::clipboard_payload::prepare_text(preview.output())
            .map_err(|_| board_changed())?;
        preview.publish(self, payload)
    }
}

#[cfg(test)]
#[path = "macos_text_actions_tests.rs"]
mod tests;
