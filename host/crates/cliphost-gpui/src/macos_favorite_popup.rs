//! Both the star hover and the explicit command use the same GPUI popup.
//! It returns the chosen folder. Only the original history task can commit
//! after checking its session, selection, source revision and menu lease.
use super::super::{
    model::{Choices, Folder, Layout},
    FavoriteSavePopup,
};
use super::{unavailable, Destination, Picker};
use crate::{
    platform::popup,
    preview::DesignTokens,
};
use cliphost_core::HostState;
use gpui::{prelude::*, App, AppContext, Context, DisplayId, Window, WindowHandle};
use std::rc::Rc;
use tokio::sync::oneshot;

unsafe extern "C" {
    fn eaclip_destination_anchor(lease: u64, out: *mut popup::Anchor) -> bool;
}

pub(crate) struct Placement {
    layout: Layout,
    display: DisplayId,
    explicit: bool,
}

pub(crate) enum Loaded {
    Native(Picker),
    Cascade(Cascade),
}

pub(crate) struct Cascade {
    placement: Placement,
    choices: Choices,
}

pub(crate) enum Pending {
    Native(Picker),
    Popup(oneshot::Receiver<Option<Destination>>),
}

impl Pending {
    pub(crate) async fn choose(self, lease: u64) -> Result<Option<Destination>, String> {
        match self {
            Self::Native(picker) => picker.choose(lease).await,
            Self::Popup(response) => Ok(response.await.unwrap_or(None)),
        }
    }
}

impl Picker {
    fn supports_cascade(folders: usize, truncated: bool) -> bool {
        !truncated && folders <= 1024
    }

    pub(crate) fn placement(lease: u64, explicit: bool, cx: &App) -> Option<Placement> {
        let mut anchor = popup::Anchor::default();
        if !unsafe { eaclip_destination_anchor(lease, &mut anchor) } {
            return None;
        }
        let display = cx
            .displays()
            .into_iter()
            .find(|screen| u32::from(screen.id()) == anchor.display)?
            .id();
        let layout = Layout::for_popup(anchor.work.tuple(), anchor.trigger.tuple())?;
        Some(Placement { display, layout, explicit })
    }

    pub(crate) fn load(host: &HostState, placement: Option<Placement>) -> Result<Loaded, String> {
        let choices = Choices::parse(&host.favorite_save_choices()?)?;
        Ok(Self::from_tree(choices, placement))
    }

    fn from_tree(choices: Choices, placement: Option<Placement>) -> Loaded {
        match placement {
            // Search can match every path. The native table virtualizes
            // unusually large trees and reports a truncated traversal.
            Some(placement) if Self::supports_cascade(choices.folders.len(), choices.truncated) => {
                Loaded::Cascade(Cascade { placement, choices })
            }
            _ => Loaded::Native(Self::from_choices(choices)),
        }
    }
}

impl Cascade {
    pub(crate) fn show(
        self,
        host: &HostState,
        lease: u64,
        ids: &[String],
        tokens: &DesignTokens,
        dark: bool,
        cx: &mut App,
    ) -> Result<(Option<WindowHandle<FavoriteSavePopup>>, Pending), String> {
        if ids.is_empty() || !host.native_context_menu_is_current(lease) {
            return Err(unavailable());
        }
        let Placement { layout, display, explicit } = self.placement;
        let handle = FavoriteSavePopup::create(
            host,
            tokens,
            dark,
            layout,
            Some(display),
            Rc::new(|_, _, _| {}),
            cx,
        )?;
        let (tx, rx) = oneshot::channel();
        let ok = handle
            .update(cx, |view, window, cx| {
                view.begin_pick(lease, ids, self.choices, tx, window, cx);
                if popup::Target::Destination(display, lease)
                    .present(window, layout.rect, layout.initial_regions()).is_err()
                {
                    return false;
                }
                view.watch(explicit, window, cx);
                cx.notify();
                true
            })
            .unwrap_or(false);
        if !ok {
            // Leaving the star while its tree loads is an ordinary dismissal.
            // Closing the view resolves this request with no selection.
            FavoriteSavePopup::hide(handle, cx);
        }
        Ok((ok.then_some(handle), Pending::Popup(rx)))
    }
}

impl FavoriteSavePopup {
    fn begin_pick(
        &mut self,
        lease: u64,
        ids: &[String],
        choices: Choices,
        tx: oneshot::Sender<Option<Destination>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.lease = lease;
        self.ids = ids.to_vec();
        self.reset(window, cx);
        self.choices = choices;
        self.pick = Some(tx);
        self.loading = false;
    }

    pub(in crate::favorite_save) fn cancel_pick(&mut self) -> bool {
        if let Some(reply) = self.pick.take() {
            let _ = reply.send(None);
            return true;
        }
        false
    }

    pub(in crate::favorite_save) fn commit_pick(
        &mut self,
        folder: Option<Folder>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pick.is_none()
            || !self.current()
            || self.saving
            || self.loading
            || self.search.read(cx).is_composing()
        {
            return;
        }
        if !cliphost_core::is_headless() && popup::pointer(window, &self.host, self.lease).is_none()
        {
            self.cancel(cx);
            return;
        }
        if let Some(ref selected) = folder {
            if self.choices.destination(&selected.path).as_ref() != Some(selected) {
                return;
            }
        }
        self.finished = true;
        self.branch_task = None;
        self.branch_from = None;
        if let Some(reply) = self.pick.take() {
            let _ = reply.send(Some(Destination {
                revision: self.choices.revision.clone(),
                folder,
            }));
        }
    }
}

// The Metal fixture uses live GPUI layout, pointer dispatch, keyboard
// navigation and the ordinary lease gate. Never show or save the fixture.
#[cfg(debug_assertions)]
impl FavoriteSavePopup {
    #[doc(hidden)]
    pub fn exercise_mac_popup(host: &HostState, tokens: &DesignTokens, app: &mut App) {
        use super::super::model::ChoiceMode;
        use gpui::{
            point, px, AnyWindowHandle, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
            PlatformInput,
        };
        use std::time::Instant;
        assert!(cliphost_core::is_headless());
        assert_eq!(
            std::env::var("EACLIP_MAC_WORKSPACE_VISUAL").as_deref(),
            Ok("1")
        );
        let data = serde_json::json!({
            "dragRevision":"tree-7",
            "orderedRootItems":["a","b"],
            "items":{"a":{"title":"工作","isFolder":true},"b":{"title":"生活","isFolder":true},
                 "notes":{"title":"笔记","isFolder":true}},
            "childrenById":{"a":["notes"],"b":["notes"]},
            "recentFolders":[{"id":"notes","path":["b","notes"]}]
        });
        let layout = Layout::for_popup((0, 0, 1160, 720), (70, 50, 20, 20)).unwrap();
        let display = app.primary_display().unwrap().id();
        host.request_show();
        let lease = crate::menu::next_lease();
        assert!(host.try_acquire_history_star(lease));
        let handle = Self::create(
            host,
            tokens,
            false,
            layout,
            Some(display),
            Rc::new(|_, _, _| panic!("the GPUI picker must reply through its own channel")),
            app,
        )
        .unwrap();
        let (tx, mut rx) = oneshot::channel();
        handle
            .update(app, |view, window, cx| {
                view.begin_pick(
                    lease,
                    &["entry".into()],
                    Choices::parse(&data).unwrap(),
                    tx,
                    window,
                    cx,
                );
                assert_eq!(view.column_choices(0)[0].folder.path, ["b", "notes"]);
                view.query = "生活 / 笔".to_owned();
                let matches = view.column_choices(0);
                assert_eq!(matches.len(), 1);
                assert_eq!(matches[0].folder.path, ["b", "notes"]);
                view.query.clear();
                assert!(view.current());
                cx.notify();
            })
            .unwrap();
        let draw = |app: &mut App| {
            AnyWindowHandle::from(handle)
                .update(app, |_, window, cx| {
                    window.refresh();
                    window.draw(cx).clear();
                })
                .unwrap()
        };
        draw(app);
        handle
            .update(app, |view, window, cx| {
                let folder = view.choices.members(&[])[0].clone();
                view.open_column(folder, 0, true, window, cx);
                assert_eq!(view.columns.len(), 2);
                view.back(1, window, cx);
                assert_eq!(view.columns.len(), 1);
                let folder = view.choices.members(&[])[0].clone();
                view.open_column(folder, 0, true, window, cx);
            })
            .unwrap();
        draw(app);
        let position = handle
            .update(app, |view, _, _| {
                let cards = view.card_regions.borrow();
                assert_eq!(cards.len(), 2);
                let rows = view.row_bounds.borrow();
                let rect = rows[&(1, ChoiceMode::Browse, vec!["a".into(), "notes".into()])];
                assert!(rect.0 > cards[&0].0 + 220.);
                point(px(rect.0 + 24.), px(rect.1 + 14.))
            })
            .unwrap();
        assert!(rx.try_recv().is_err());
        AnyWindowHandle::from(handle)
            .update(app, |_, window, cx| {
                for event in [
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position,
                        ..Default::default()
                    }),
                    PlatformInput::MouseDown(MouseDownEvent {
                        position,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    PlatformInput::MouseUp(MouseUpEvent {
                        position,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                ] {
                    window.dispatch_input(event, cx);
                    window.refresh();
                    window.draw(cx).clear();
                }
            })
            .unwrap();
        let answer = rx.try_recv().unwrap().unwrap();
        assert_eq!(answer.revision, "tree-7");
        assert_eq!(answer.folder.unwrap().path, ["a", "notes"]);
        assert!(host.release_native_context_menu(lease));

        // The explicit command holds a regular context lease and can navigate
        // the very same tree before the user gives focus to search.
        let explicit = crate::menu::next_lease();
        assert!(host.acquire_native_context_menu(explicit, "clipboard"));
        let click = Placement {
            layout: Layout::for_popup((0, 0, 1160, 720), (70, 50, 1, 1)).unwrap(),
            display,
            explicit: true,
        };
        let Loaded::Cascade(cascade) = Picker::from_tree(Choices::parse(&data).unwrap(), Some(click))
        else { panic!("click should use the shared cascade") };
        assert!(cascade.placement.explicit);
        let (tx, mut rx) = oneshot::channel();
        let now = Instant::now();
        let delay = crate::motion::FAVORITE_SAVE_DISMISS;
        handle.update(app, |view, window, cx| {
            view.begin_pick(explicit, &["entry".into()], cascade.choices, tx, window, cx);
            for time in [now, now + delay * 2] {
                assert!(view.keep_open_for_pointer(Some(false), cascade.placement.explicit, time, window, cx));
            }
        }).unwrap();
        // A delayed close from the previous hover must not retire this picker.
        Self::hide_matching(handle, Some(lease), app);
        handle.update(app, |view, window, cx| {
            assert!(view.current());
            assert!(view.navigate_key("down", false, window, cx));
            assert!(!view.navigate_key("enter", true, window, cx));
            assert!(rx.try_recv().is_err());
            assert!(view.navigate_key("enter", false, window, cx));
        }).unwrap();
        assert_eq!(rx.try_recv().unwrap().unwrap().folder.unwrap().path, ["b", "notes"]);
        assert!(host.release_native_context_menu(explicit));

        // Drive the same pointer samples as the watcher without moving the
        // user's mouse or waiting for a timer on the build machine.
        for explicit in [false, true] {
            let lease = crate::menu::next_lease();
            if explicit {
                assert!(host.acquire_native_context_menu(lease, "clipboard"));
            } else {
                assert!(host.try_acquire_history_star(lease));
            }
            let (tx, mut rx) = oneshot::channel();
            handle.update(app, |view, window, cx| {
                view.begin_pick(lease, &["entry".into()], Choices::parse(&data).unwrap(), tx, window, cx);
                for (inside, time) in [
                    (false, now),
                    (true, now + delay / 2),
                    (false, now + delay),
                    (false, now + delay + delay / 2),
                ] {
                    assert!(view.keep_open_for_pointer(Some(inside), explicit, time, window, cx));
                }
                assert!(matches!(rx.try_recv(), Err(oneshot::error::TryRecvError::Empty)));
                let pointer = if explicit { None } else { Some(false) };
                assert!(!view.keep_open_for_pointer(pointer, explicit, now + delay * 2, window, cx));
                assert!(view.finished && view.pick.is_none());
                view.commit_pick(None, window, cx);
                view.cancel(cx);
            }).unwrap();
            assert!(rx.try_recv().unwrap().is_none());
            assert!(host.release_native_context_menu(lease));
        }

        // With no corresponding AppKit destination the real attach must
        // fail, return a cancellation and leave lease release to the owner.
        let missing = crate::menu::next_lease();
        assert!(host.try_acquire_history_star(missing));
        let cascade = Cascade {
            placement: Placement { layout, display, explicit: false },
            choices: Choices::parse(&data).unwrap(),
        };
        let (popup, pending) = cascade.show(host, missing, &["entry".into()], tokens, false, app).unwrap();
        assert!(popup.is_none());
        let Pending::Popup(mut reply) = pending else { panic!("expected a GPUI reply") };
        assert!(reply.try_recv().unwrap().is_none());
        assert!(host.release_native_context_menu(missing));

        let original = crate::menu::next_lease();
        assert!(host.try_acquire_history_star(original));
        let (tx, mut rx) = oneshot::channel();
        handle
            .update(app, |view, window, cx| {
                view.begin_pick(
                    original,
                    &["entry".into()],
                    Choices::parse(&data).unwrap(),
                    tx,
                    window,
                    cx,
                );
                assert!(host.release_native_context_menu(original));
                view.commit_pick(None, window, cx);
                assert!(rx.try_recv().is_err());
                view.cancel(cx);
            })
            .unwrap();
        assert!(rx.try_recv().unwrap().is_none());
        Self::hide_matching(handle, Some(original), app);
        println!("Shared GPUI favorite popup selected the right nested path and rejected a retired menu on Metal.");
        println!("GPUI favorite popup kept explicit picks open, timed out hover and cancelled invalid panels on Metal.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_favorite_destination_click_and_hover_share_cascade_with_sheet_limits() {
        let work = (0, 24, 960, 600);
        for trigger in [(24, 50, 1, 1), (913, 590, 22, 22)] {
            assert!(Layout::for_popup(work, trigger).is_some());
        }
        assert!(Layout::for_popup((0, 0, 272, 600), (70, 50, 1, 1)).is_none());
        assert!(Picker::supports_cascade(1024, false));
        assert!(!Picker::supports_cascade(1025, false));
        assert!(!Picker::supports_cascade(1, true));
        // VoiceOver and compact screens have no placement. Keep both
        // occurrences of a shared folder in the native sheet.
        let choices = Choices::parse(&serde_json::json!({
            "dragRevision": "folders-v1", "orderedRootItems": ["a", "b"],
            "items": {
                "a": {"title":"A","isFolder":true}, "b": {"title":"B","isFolder":true},
                "n": {"title":"Notes","isFolder":true}
            },
            "childrenById": {"a":["n"], "b":["n"]}
        })).unwrap();
        let Loaded::Native(picker) = Picker::from_tree(choices, None)
            else { panic!("no placement must use the sheet") };
        assert!(picker.targets.iter().any(|f| f.path == ["a", "n"]));
        assert!(picker.targets.iter().any(|f| f.path == ["b", "n"]));
    }
}
