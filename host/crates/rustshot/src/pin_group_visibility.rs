//! Both backends choose one direction for a live group, never invert each
//! member separately. A mixed group must hide first to avoid revealing pins.
pub(crate) fn target_hidden(members: usize, visible: usize) -> Option<bool> {
    (members > 0 && visible <= members).then_some(visible != 0)
}

/// AppKit passes counts from one main-thread snapshot. No pin identity,
/// contents, titles or window handles leave the shelf.
#[cfg(any(target_os = "macos", test))]
#[no_mangle]
extern "C" fn rustshot_pin_group_visibility(members: usize, visible: usize) -> i32 {
    target_hidden(members, visible).map_or(-1, |hide| hide as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_pin_group_mixed_visibility_hides_then_restores_in_place() {
        for members in 1..=24 {
            for visible in 0..=members {
                let hide = visible != 0;
                assert_eq!(target_hidden(members, visible), Some(hide));
                assert_eq!(rustshot_pin_group_visibility(members, visible), hide as i32);
                let next = if hide { 0 } else { members };
                assert_eq!(target_hidden(members, next), Some(!hide));
            }
        }
    }

    #[test]
    fn macos_pin_group_empty_or_inconsistent_snapshot_has_no_action() {
        for (members, visible) in [(0, 0), (0, 1), (2, 3), (1, usize::MAX)] {
            assert_eq!(target_hidden(members, visible), None);
            assert_eq!(rustshot_pin_group_visibility(members, visible), -1);
        }
        // The shared rule must not impose AppKit's window limit on Windows.
        assert_eq!(target_hidden(100, 1), Some(true));
    }
}
