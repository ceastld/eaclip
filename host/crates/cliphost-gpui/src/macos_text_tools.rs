//! Explicit local text processing from an existing selection. AppKit receives
//! labels and read-only previews. Record IDs, rule data, tokens and the only
//! copy capability stay on the Rust side of the session.
use cliphost_core::i18n::tr;
use serde::Serialize;
use serde_json::Value;

const MAX_RULES: usize = 4096;
const MAX_LABEL_BYTES: usize = 8 * 1024 * 1024;

#[derive(Serialize)]
struct Rule {
    #[serde(skip)]
    id: String,
    #[serde(skip)]
    token: String,
    title: String,
    group: String,
    kind: &'static str,
    common: bool,
    builtin: bool,
}

fn line(s: &str) -> String {
    s.chars()
        .take(180)
        .map(|c| {
            if c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
                ' '
            } else {
                c
            }
        })
        .collect::<String>()
        .trim()
        .to_owned()
}

fn rules(list: &Value) -> Result<Vec<Rule>, String> {
    let mut items = vec![];
    for item in list["actions"].as_array().into_iter().flatten() {
        if item["supported"] != true {
            continue;
        }
        let kind = match item["type"].as_str() {
            Some("Internal") => tr("内置操作", "Built-in operation"),
            Some("SingleReplace") => tr("替换", "Replace"),
            Some("Pair") => tr("前后缀", "Wrap text"),
            Some("Send") => tr("固定文本", "Fixed text"),
            Some("ZExpression") if item["data"]["Expresstion"].is_string() => {
                tr("本地表达式", "Local expression")
            }
            _ => continue,
        };
        let (Some(id), Some(token)) = (item["id"].as_str(), item["ruleToken"].as_str()) else {
            continue;
        };
        if id.is_empty() || token.is_empty() {
            continue;
        }
        if items.len() == MAX_RULES {
            return Err(tr(
                "文本操作过多，请先整理规则。",
                "Too many text actions. Review your rules first.",
            )
            .into());
        }
        let mut title = line(item["title"].as_str().unwrap_or_default());
        // Summary may include the full Send payload, so never use it as a fallback.
        if title.is_empty() {
            title = format!("{kind} · {}", items.len() + 1);
        }
        items.push(Rule {
            id: id.into(),
            token: token.into(),
            title,
            group: line(item["group"].as_str().unwrap_or_default()),
            kind,
            common: item["common"] == true,
            builtin: item["builtin"] == true,
        });
    }
    items.sort_by_key(|rule| (rule.builtin, !rule.common));
    if items.is_empty() {
        return Err(tr(
            "没有可用的本地文本操作。",
            "No local text actions are available.",
        )
        .into());
    }
    Ok(items)
}

fn labels(items: &[Rule]) -> Option<Vec<u8>> {
    let data = serde_json::to_vec(items).ok()?;
    (!items.is_empty() && items.len() <= MAX_RULES && data.len() <= MAX_LABEL_BYTES).then_some(data)
}

#[derive(Clone, Copy, Eq, PartialEq, Debug)]
struct Pick {
    row: usize,
    serial: u64,
}

// A → B → A is a new request, even if the first computation just finished.
fn consume<T>(slot: &mut Option<(Pick, T)>, requested: Pick) -> Option<T> {
    let (shown, value) = slot.take()?;
    (shown == requested && requested.serial != 0).then_some(value)
}

// A menu can lose its original offer; never replace it with a later offer
// even when both applications have the same display name.
fn same_return<T: Eq>(shown: Option<&T>, current: Option<&T>, idle: bool) -> bool {
    idle && shown.is_some() && shown == current
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
pub(crate) use native::{Outcome, Owner};

#[cfg(all(target_os = "macos", feature = "fusion"))]
mod native {
    use super::*;
    use crate::macos_return::{self, Destination};
    use cliphost_core::{
        host::{MacListPaste, MacTextPreview, NativeClipboardActionRequest},
        i18n::is_english,
        HostState,
    };
    use gpui::AsyncApp;
    use std::{cell::RefCell, sync::Arc, time::Duration};
    use tokio::sync::watch;

    unsafe extern "C" {
        fn ec_rules_arm(lease: u64) -> bool;
        fn ec_rules_open(
            lease: u64,
            json: *const u8,
            len: usize,
            count: usize,
            english: bool,
            token: u64,
            app: *const u8,
            name_len: usize,
            send: extern "C" fn(u64, u32, i32, u64),
        ) -> bool;
        fn ec_rules_result(
            lease: u64,
            row: usize,
            serial: u64,
            input: *const u8,
            in_len: usize,
            output: *const u8,
            out_len: usize,
            ok: bool,
        ) -> bool;
        fn ec_rules_confirmed(lease: u64, row: usize, serial: u64) -> bool;
        fn ec_rules_disable_paste(lease: u64);
        fn ec_rules_paste_confirmed(
            lease: u64,
            row: usize,
            serial: u64,
            token: u64,
            leave: bool,
        ) -> bool;
        fn ec_return_rules_restored(token: u64) -> bool;
        fn ec_rules_copied(lease: u64);
        fn ec_rules_close(lease: u64);
    }

    pub(crate) enum Outcome {
        Cancelled,
        Copied,
        Paste(MacListPaste),
        Manage,
    }

    #[derive(Clone, Copy)]
    enum Event {
        NoSelection,
        Cancel,
        Manage,
        Preview(Pick),
        Copy(Pick),
        Paste(Pick),
    }

    thread_local! {
        // AppKit callbacks cannot borrow the GPUI application. A watch channel
        // leaves a single latest choice pending during a slow transformation.
        static CHANNEL: RefCell<Option<(u64, watch::Sender<Event>)>> = const { RefCell::new(None) };
    }

    extern "C" fn send(lease: u64, code: u32, index: i32, serial: u64) {
        let _ = CHANNEL.try_with(|cell| {
            let Ok(slot) = cell.try_borrow() else { return };
            let Some((current, tx)) = slot.as_ref() else {
                return;
            };
            if lease != *current {
                return;
            }
            let pick = Pick {
                row: index as usize,
                serial,
            };
            let event = match code {
                1 if index < 0 => Event::NoSelection,
                1 if serial != 0 => Event::Preview(pick),
                2 if index >= 0 && serial != 0 => Event::Copy(pick),
                3 => Event::Manage,
                4 if index >= 0 && serial != 0 => Event::Paste(pick),
                _ => Event::Cancel,
            };
            let _ = tx.send(event);
        });
    }

    fn unavailable() -> String {
        tr(
            "窗口或记录已变化，请重新选择文本操作。",
            "The window or selection changed. Choose Text Actions again.",
        )
        .into()
    }

    fn paste_expired() -> String {
        tr(
            "目标、权限或剪贴板已变化，已取消粘贴。请从目标应用重新唤出列表。",
            "Destination, permission or clipboard changed. Reopen the list from the target app.",
        )
        .into()
    }

    pub(crate) struct Owner(u64);
    impl Drop for Owner {
        fn drop(&mut self) {
            let _ = CHANNEL.try_with(|slot| {
                slot.borrow_mut().take_if(|(lease, _)| *lease == self.0);
            });
            unsafe { ec_rules_close(self.0) }
        }
    }

    impl Owner {
        // Called before the native context menu opens, fixing the parent window.
        pub(crate) fn arm(lease: u64) -> Option<Self> {
            if cfg!(test)
                || cliphost_core::is_headless()
                || cliphost_core::NATIVE_ACCEPTANCE_BUILD
                || std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() == Ok("1")
            {
                return None;
            }
            if unsafe { ec_rules_arm(lease) } {
                Some(Self(lease))
            } else {
                None
            }
        }

        pub(crate) async fn run(
            owner: Option<Self>,
            host: &Arc<HostState>,
            ids: &[String],
            favorite: bool,
            shown: Option<&Destination>,
            ticket: &NativeClipboardActionRequest,
            cx: &mut AsyncApp,
            current: impl Fn(&mut AsyncApp) -> bool,
        ) -> Result<Outcome, String> {
            let owner = owner.ok_or_else(unavailable)?;
            let lease = owner.0;
            let valid = |cx: &mut AsyncApp| {
                host.native_context_menu_is_current(lease)
                    && host.is_native_clipboard_action_current(ticket)
                    && current(cx)
            };
            if !valid(cx) || ids.is_empty() || ids.len() > 50 || (favorite && ids.len() != 1) {
                return Err(unavailable());
            }
            // Observe changeCount only after the user actually chose Text Actions.
            let version = HostState::macos_quick_version().ok_or_else(unavailable)?;
            let worker = host.clone();
            let options = cx
                .background_executor()
                .spawn(async move { rules(&worker.macos_text_action_list()) })
                .await?;
            let payload = labels(&options).ok_or_else(unavailable)?;
            let return_current = || {
                shown.is_some()
                    && same_return(
                        shown,
                        macos_return::destination(host).as_ref(),
                        host.macos_history_output_idle(),
                    )
            };
            let mut target = shown.filter(|_| return_current());
            let name = target.map_or("", |app| app.name.as_str());
            let (tx, mut rx) = watch::channel(Event::NoSelection);
            CHANNEL.with(|cell| cell.replace(Some((lease, tx))));
            if !valid(cx)
                || !unsafe {
                    ec_rules_open(
                        lease,
                        payload.as_ptr(),
                        payload.len(),
                        ids.len(),
                        is_english(),
                        target.map_or(0, Destination::token),
                        name.as_ptr(),
                        name.len(),
                        send,
                    )
                }
            {
                return Err(unavailable());
            }
            let mut ready: Option<(Pick, MacTextPreview)> = None;
            loop {
                tokio::select! {
                    changed = rx.changed() => if changed.is_err() { return Ok(Outcome::Cancelled) },
                    _ = cx.background_executor().timer(Duration::from_millis(300)) => {
                        if !valid(cx) { return Ok(Outcome::Cancelled); }
                        if target.is_some() && !return_current() {
                            target = None;
                            unsafe { ec_rules_disable_paste(lease) };
                        }
                        continue;
                    }
                }
                let event = *rx.borrow_and_update();
                if !valid(cx) {
                    return Ok(Outcome::Cancelled);
                }
                match event {
                    Event::Cancel => return Ok(Outcome::Cancelled),
                    Event::Manage => return Ok(Outcome::Manage),
                    Event::NoSelection => ready = None,
                    Event::Preview(pick) => {
                        ready = None;
                        let rule = options.get(pick.row).ok_or_else(unavailable)?;
                        let (id, token) = (rule.id.clone(), rule.token.clone());
                        let request = ticket.clone();
                        let worker = host.clone();
                        let selected = ids.to_vec();
                        let mut task = cx.background_executor().spawn(async move {
                            worker.macos_text_action_preview(
                                &selected, favorite, &id, &token, version, &request,
                            )
                        });
                        // A blocked store read must not keep the sheet modal. Watch
                        // dismissal separately so only the latest pending selection
                        // runs after this job, without starting concurrent previews.
                        let mut dismissal = rx.clone();
                        let result = loop {
                            tokio::select! {
                                biased;
                                stop = dismissal.wait_for(|event| matches!(event, Event::Cancel | Event::Manage)) => {
                                    return Ok(if matches!(stop.as_deref(), Ok(Event::Manage)) {
                                        Outcome::Manage
                                    } else {
                                        Outcome::Cancelled
                                    });
                                }
                                _ = cx.background_executor().timer(Duration::from_millis(300)) => {
                                    if !valid(cx) { return Ok(Outcome::Cancelled); }
                                }
                                result = &mut task => break result,
                            }
                        };
                        if !valid(cx) {
                            return Ok(Outcome::Cancelled);
                        }
                        if rx.has_changed().unwrap_or(true) {
                            continue;
                        }
                        let (input, output) = match &result {
                            Ok(snapshot) => (snapshot.input(), snapshot.output()),
                            Err(error) => ("", error.as_str()),
                        };
                        // Cocoa copies both UTF-8 buffers synchronously and
                        // accepts a result only for the same selection serial.
                        if unsafe {
                            ec_rules_result(
                                lease,
                                pick.row,
                                pick.serial,
                                input.as_ptr(),
                                input.len(),
                                output.as_ptr(),
                                output.len(),
                                result.is_ok(),
                            )
                        } {
                            ready = result.ok().map(|data| (pick, data));
                        }
                    }
                    Event::Paste(pick) => {
                        let preview = consume(&mut ready, pick).ok_or_else(unavailable)?;
                        let token = target.ok_or_else(paste_expired)?.token();
                        let confirmed = |leave| unsafe {
                            ec_rules_paste_confirmed(lease, pick.row, pick.serial, token, leave)
                        };
                        if !return_current() || !confirmed(false) {
                            return Err(paste_expired());
                        }
                        let worker = host.clone();
                        let plan = cx
                            .background_executor()
                            .spawn(async move { worker.macos_prepare_text_paste(preview) })
                            .await?;
                        if !valid(cx) || !return_current() || !confirmed(true) {
                            return Err(paste_expired());
                        }
                        // Closing a sheet restores the parent's key status asynchronously.
                        // Do not activate another app during this transition.
                        drop(owner);
                        for _ in 0..75 {
                            gpui::Timer::after(Duration::from_millis(20)).await;
                            if !valid(cx) || !return_current() {
                                return Err(paste_expired());
                            }
                            if unsafe { ec_return_rules_restored(token) } {
                                return Ok(Outcome::Paste(plan));
                            }
                        }
                        return Err(paste_expired());
                    }
                    Event::Copy(pick) => {
                        let preview = consume(&mut ready, pick).ok_or_else(unavailable)?;
                        if !unsafe { ec_rules_confirmed(lease, pick.row, pick.serial) } {
                            return Ok(Outcome::Cancelled);
                        }
                        let worker = host.clone();
                        cx.background_executor()
                            .spawn(async move { worker.macos_text_action_copy(preview) })
                            .await?;
                        unsafe { ec_rules_copied(lease) };
                        cx.background_executor()
                            .timer(Duration::from_millis(440))
                            .await;
                        return Ok(Outcome::Copied);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn macos_text_tools_labels_never_include_payloads_ids_tokens_or_unavailable_rules() {
        let input = json!({"actions":[
            {"id":"hidden-id","ruleToken":"opaque","type":"Pair","supported":true,"group":"Group\nA","title":"Wrap"},
            {"id":"4","ruleToken":"t4","supported":true,"type":"Internal","builtin":true,"title":"JSON"},
            {"id":"5","ruleToken":"t5","supported":true,"type":"Send","common":true,
             "summary":"PRIVATE-BODY","data":{"Text":"PRIVATE-BODY"}},
            {"id":"6","ruleToken":"t6","supported":false,"type":"SingleReplace","title":"unsupported"},
            {"id":"7","ruleToken":"t7","supported":true,"type":"ZExpression","title":"external"},
            {"id":"8","ruleToken":"t8","supported":true,"type":"QuickerAction","title":"external"},
            {"id":"9","ruleToken":"","supported":true,"type":"Internal"}
        ]});
        let options = rules(&input).unwrap();
        assert_eq!(options.len(), 3);
        assert_eq!(options[0].id, "5");
        assert_eq!(options[1].token, "opaque");
        assert!(options[2].builtin);
        let json = String::from_utf8(labels(&options).unwrap()).unwrap();
        assert!(json.contains("Group A"));
        for secret in [
            "PRIVATE-BODY",
            "hidden-id",
            "opaque",
            "unsupported",
            "external",
        ] {
            assert!(!json.contains(secret));
        }
        assert!(rules(&json!({"actions":[]})).is_err());
        assert!(labels(&[]).is_none());
    }

    #[test]
    fn macos_text_tools_local_expression_labels_omit_the_template() {
        let list = json!({"actions":[
            {"type":"ZExpression","id":"12","ruleToken":"token","supported":true,
                "data":{"Expresstion":"$$private {text}"}},
            {"type":"ZExpression","id":"13","ruleToken":"token","supported":false,
                "title":"unsupported","data":{"Expresstion":"$={[cliptext]}"}}
        ]});
        let options = rules(&list).unwrap();
        assert_eq!(options.len(), 1);
        assert_eq!(options[0].id, "12");
        let json = String::from_utf8(labels(&options).unwrap()).unwrap();
        assert!(json.contains(tr("本地表达式", "Local expression")));
        assert!(!json.contains("private") && !json.contains("unsupported"));
    }

    #[test]
    fn macos_text_tools_return_requires_the_same_live_target_and_idle_output() {
        let target = (54, "Notes");
        assert!(same_return(Some(&target), Some(&target), true));
        assert!(!same_return(Some(&target), Some(&(55, "Notes")), true));
        assert!(!same_return(Some(&target), Some(&target), false));
        assert!(!same_return(Some(&target), None, true));
        assert!(!same_return(None, Some(&target), true));
        assert!(!same_return::<u64>(None, None, true));
    }

    #[test]
    fn macos_text_tools_copy_requires_the_last_displayed_preview_exactly_once() {
        let shown = Pick { row: 4, serial: 6 };
        for stale in [Pick { row: 5, serial: 6 }, Pick { row: 4, serial: 8 }] {
            let mut slot = Some((shown, "snapshot"));
            assert!(consume(&mut slot, stale).is_none());
            assert!(consume(&mut slot, shown).is_none());
        }
        let mut slot = Some((shown, "snapshot"));
        assert_eq!(consume(&mut slot, shown), Some("snapshot"));
        assert!(consume(&mut slot, shown).is_none());
        assert_eq!(line(&"测".repeat(190)).chars().count(), 180);
    }
}
