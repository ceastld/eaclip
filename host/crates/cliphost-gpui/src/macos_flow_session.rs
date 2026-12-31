//! GPUI owns the validated profile and dispatch. AppKit owns only menu
//! labels, shortcut reservations and the preferences blob.
use super::*;
use crate::macos_capture_feature as feature;
use gpui::App;
use std::rc::Rc;

type Runner = Rc<dyn Fn(Plan, u64, &mut App)>;
struct Session {
    profile: Result<Profile, &'static str>,
    revision: u64,
    run: Runner,
    persist: fn(&Profile, u64) -> Result<u64, &'static str>,
}
impl gpui::Global for Session {}

unsafe extern "C" {
    fn eaclip_capture_flows_read(out: *mut u8, cap: usize) -> isize;
    fn eaclip_capture_flows_set(
        menu: *const u8,
        length: usize,
        profile: *const u8,
        size: usize,
        previous: u64,
        next: u64,
    ) -> i32;
}

fn read() -> Result<Profile, &'static str> {
    let mut buf = vec![0; LIMIT];
    let count = unsafe { eaclip_capture_flows_read(buf.as_mut_ptr(), buf.len()) };
    match count {
        0 => Ok(Profile::default()),
        n if n > 0 && n as usize <= LIMIT => Profile::load(&buf[..n as usize]),
        _ => Err(invalid()),
    }
}

fn publish(profile: &Profile, previous: u64) -> Result<u64, &'static str> {
    profile.validate()?;
    let next = previous.checked_add(1).ok_or_else(invalid)?;
    let rows: Vec<_> = profile
        .rows
        .iter()
        .map(|row| {
            let (zh, en) = row.titles();
            (
                zh,
                en,
                row.enabled && row.menu,
                if row.enabled { row.key } else { 0 },
            )
        })
        .collect();
    let menu = serde_json::to_vec(&rows).map_err(|_| invalid())?;
    let bytes = if previous == 0 {
        Vec::new()
    } else {
        serde_json::to_vec(profile).map_err(|_| invalid())?
    };
    if bytes.len() > LIMIT || menu.len() > LIMIT {
        return Err(invalid());
    }
    let status = unsafe {
        eaclip_capture_flows_set(
            menu.as_ptr(),
            menu.len(),
            bytes.as_ptr(),
            bytes.len(),
            previous,
            next,
        )
    };
    match status {
        0 => Ok(next),
        2 => Err(tr(
            "快捷键已占用或已保留，请换一个。",
            "That shortcut is already used or reserved.",
        )),
        3 => Err(tr(
            "设置未能保存，原流程仍有效。",
            "Could not save. Previous actions are unchanged.",
        )),
        _ => Err(invalid()),
    }
}

/// Installed only on the interactive host. No profile reads in fixtures.
pub fn install(cx: &mut App, runner: impl Fn(Plan, u64, &mut App) + 'static) {
    if cliphost_core::is_headless() || cx.try_global::<Session>().is_some() {
        return;
    }
    rustshot::macos_recognition_actions::install_url_validator(|body| {
        if crate::sensitive_text::contains_sensitive_text(body) {
            return None;
        }
        cliphost_core::macos_link::validated_url(body)
    });
    let profile = read().and_then(|profile| {
        publish(&profile, 0)?;
        Ok(profile)
    });
    cx.set_global(Session {
        profile,
        revision: 1,
        run: Rc::new(runner),
        persist: publish,
    });
}

#[cfg(debug_assertions)]
pub(crate) fn install_fixture(cx: &mut App) -> Rc<std::cell::Cell<Option<Plan>>> {
    assert!(cliphost_core::is_headless());
    assert!(cx.try_global::<Session>().is_none());
    let receipt = Rc::new(std::cell::Cell::new(None));
    let sent = receipt.clone();
    cx.set_global(Session {
        profile: Ok(Profile::default()),
        revision: 1,
        persist: |profile, revision| {
            let bytes = serde_json::to_vec(profile).unwrap();
            assert_eq!(Profile::load(&bytes).unwrap(), *profile);
            Ok(revision + 1)
        },
        run: Rc::new(move |plan, _, _| {
            assert!(cliphost_core::is_headless());
            assert!(sent.replace(Some(plan)).is_none());
        }),
    });
    receipt
}

pub(crate) fn snapshot(cx: &App) -> Result<(u64, Profile), &'static str> {
    let session = cx.try_global::<Session>().ok_or_else(invalid)?;
    Ok((session.revision, session.profile.clone()?))
}

pub(crate) fn apply(profile: Profile, expected: u64, cx: &mut App) -> Result<u64, &'static str> {
    if !feature::enabled() || !current(expected, cx) {
        return Err(invalid());
    }
    let persist = cx.global::<Session>().persist;
    let revision = persist(&profile, expected)?;
    let session = cx.global_mut::<Session>();
    session.profile = Ok(profile);
    session.revision = revision;
    Ok(revision)
}

pub fn current(revision: u64, cx: &App) -> bool {
    cx.try_global::<Session>()
        .is_some_and(|s| s.revision == revision && s.profile.is_ok())
}

pub fn dispatch(command: u32, revision: u64, cx: &mut App) {
    let Some(session) = cx.try_global::<Session>() else {
        return;
    };
    let Ok(profile) = &session.profile else {
        return;
    };
    if !feature::enabled() {
        return;
    }
    let Some(plan) = profile.resolve(command, revision, session.revision) else {
        return;
    };
    let run = session.run.clone();
    run(plan, revision, cx);
}

pub(crate) fn run(index: usize, revision: u64, cx: &mut App) {
    let generation = feature::epoch();
    if index >= MAX_ACTIONS || !feature::current(generation) {
        return;
    }
    cx.defer(move |cx| {
        if feature::current(generation) {
            dispatch(FIRST + index as u32, revision, cx);
        }
    });
}
