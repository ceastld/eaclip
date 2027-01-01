//! Shared bare Alt/Option gesture. The host identifies the physical side.
//! A snapshot, a chord, or a second side never arms on release.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct GuideGesture {
    pending: u32,
    held: u32,
}

impl GuideGesture {
    pub(crate) fn reset(&mut self) {
        self.pending = 0;
    }

    pub(crate) fn observe(
        &mut self,
        side: u32,
        down: bool,
        repeat: bool,
        held: bool,
        allowed: bool,
    ) -> bool {
        let was_held = self.held != 0;
        self.held = u32::from(held);
        if !allowed || side == 0 {
            self.reset();
        } else if !down {
            let toggle = self.pending == side && !held;
            self.reset();
            return toggle;
        } else if !held || (repeat && self.pending != side) {
            self.reset();
        } else if !repeat {
            self.pending = if was_held { 0 } else { side };
        }
        false
    }
}

#[cfg(any(target_os = "macos", test))]
#[repr(C)]
struct GuideReply {
    state: GuideGesture,
    toggle: u32,
}

// AppKit sends flagsChanged on both edges. A second Option key with the
// aggregate flag still set is deliberately treated as a conflicting down.
#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
extern "C" fn rustshot_editor_option(
    mut state: GuideGesture,
    key: u16,
    held: bool,
    allowed: bool,
) -> GuideReply {
    let side = match key {
        58 => 1,
        61 => 2,
        _ => 0,
    };
    let toggle = state.observe(side, held, false, held, allowed);
    GuideReply {
        state,
        toggle: u32::from(toggle),
    }
}

// 0 pass through, 1 toggle the pre-selection card, 2 open help,
// 3 close help, 4 consume a key while help owns the canvas.
#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
extern "C" fn rustshot_editor_help_key(
    key: u16,
    shift: bool,
    modified: bool,
    repeat: bool,
    help: bool,
    before_crop: bool,
) -> u32 {
    if help {
        return if !repeat && !modified && matches!(key, 53 | 122) {
            3
        } else {
            4
        };
    }
    if key != 122 || modified {
        0
    } else if repeat {
        4
    } else if before_crop && !shift {
        1
    } else {
        2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_capture_help_keys_distinguish_card_help_and_modal_input() {
        let key = rustshot_editor_help_key;
        assert_eq!(key(122, false, false, false, false, true), 1);
        assert_eq!(key(122, true, false, false, false, true), 2);
        assert_eq!(key(122, false, false, false, false, false), 2);
        assert_eq!(key(122, false, true, false, false, true), 0);
        assert_eq!(key(122, false, false, true, false, true), 4);
        for code in [53, 122] {
            assert_eq!(key(code, false, false, false, true, true), 3);
            assert_eq!(key(code, false, false, true, true, false), 4);
        }
        assert_eq!(key(36, false, false, false, true, false), 4);
        assert_eq!(key(120, false, false, false, false, false), 0);
    }

    #[test]
    fn macos_capture_help_option_rejects_chords_preheld_keys_and_lost_focus() {
        let step = rustshot_editor_option;
        for side in [58, 61] {
            let start = GuideGesture::default();
            let down = step(start, side, true, true);
            assert_eq!(down.toggle, 0);
            assert_eq!(step(down.state, side, false, true).toggle, 1);
            assert_eq!(step(start, side, false, true).toggle, 0);
            assert_eq!(step(down.state, side, false, false).toggle, 0);
            for other in [56, 58, 61] {
                let blocked = step(down.state, other, true, true);
                assert_eq!(step(blocked.state, side, false, true).toggle, 0);
            }
            let busy = step(start, side, true, false);
            assert_eq!(step(busy.state, side, false, true).toggle, 0);
            let mut used = down.state;
            used.reset();
            assert_eq!(step(used, side, false, true).toggle, 0);
        }
    }
}
