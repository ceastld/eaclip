//! Hovering a star does not change the list selection. A star outside the
//! current selection acts on its own row. A star inside a multi-selection
//! keeps the user's pick order, including when it differs from display order.
use std::collections::HashSet;

#[derive(Clone)]
pub(super) struct Star {
    pub(super) trigger: String,
    pub(super) ids: Vec<String>,
    primary: String,
    selection: Vec<String>,
    generation: u64,
    session: u64,
}

impl Star {
    pub(super) fn capture(
        trigger: String,
        primary: &str,
        selection: Vec<String>,
        generation: u64,
        session: u64,
    ) -> Option<Self> {
        let ids = if selection.len() > 1 && selection.contains(&trigger) {
            if selection.len() > 500 {
                return None;
            }
            selection.clone()
        } else {
            vec![trigger.clone()]
        };
        if ids.iter().any(String::is_empty) || ids.iter().collect::<HashSet<_>>().len() != ids.len()
        {
            return None;
        }
        Some(Self {
            trigger,
            ids,
            primary: primary.into(),
            selection,
            generation,
            session,
        })
    }

    pub(super) fn current(
        &self,
        primary: &str,
        selection: &[String],
        generation: u64,
        session: u64,
    ) -> bool {
        self.generation == generation
            && self.session == session
            && self.primary == primary
            && self.selection == selection
    }

    pub(super) fn available<'a>(
        &self,
        rows: impl Iterator<Item = &'a str>,
        deleting: &HashSet<String>,
    ) -> bool {
        let mut remaining: HashSet<&str> = self.ids.iter().map(String::as_str).collect();
        if remaining.iter().any(|id| deleting.contains(*id)) {
            return false;
        }
        for row in rows {
            remaining.remove(row);
            if remaining.is_empty() {
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_star_preserves_pick_order_and_never_selects_an_unrelated_row() {
        let picked = vec!["b".to_owned(), "a".to_owned()];
        let capture = |id: &str| Star::capture(id.into(), "a", picked.clone(), 4, 8).unwrap();
        let group = capture("a");
        assert_eq!(group.ids, ["b", "a"]);
        assert!(group.available(["a", "b", "c"].into_iter(), &HashSet::new()));
        assert!(!group.available(["b", "c"].into_iter(), &HashSet::new()));
        assert!(!group.available(["a", "b"].into_iter(), &HashSet::from(["a".to_owned()])));
        let outside = capture("c");
        assert_eq!(outside.ids, ["c"]);
        assert!(outside.current("a", &picked, 4, 8));
        assert!(!outside.current("b", &picked, 4, 8));
        assert!(!outside.current("a", &["a".into(), "b".into()], 4, 8));
        assert!(!outside.current("a", &picked, 5, 8));
        assert!(!outside.current("a", &picked, 4, 9));
        let empty = Star::capture("c".into(), "", vec![], 1, 2).unwrap();
        assert_eq!(empty.ids, ["c"]);
    }

    #[test]
    fn macos_star_rejects_empty_duplicate_or_excessive_batches_without_truncation() {
        assert!(Star::capture("".into(), "", vec![], 1, 2).is_none());
        assert!(Star::capture("a".into(), "a", vec!["a".into(), "a".into()], 1, 2).is_none());
        let all = (0..501).map(|i| i.to_string()).collect::<Vec<_>>();
        assert!(Star::capture("0".into(), "0", all[..500].to_vec(), 1, 2).is_some());
        assert!(Star::capture("0".into(), "0", all, 1, 2).is_none());
    }
}
