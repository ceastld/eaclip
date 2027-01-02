//! File selection is ordered. Indices are valid only for the current list.
//! Cmd appends in click order. Shift ranges and Select All use display order.
use super::*;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct Selection {
    pub(super) order: Vec<usize>,
    pub(super) active: Option<usize>,
    anchor: Option<usize>,
}

impl Selection {
    pub(super) fn single(index: Option<usize>) -> Self {
        Self {
            order: index.into_iter().collect(),
            active: index,
            anchor: index,
        }
    }

    pub(super) fn sole(&self) -> Option<usize> {
        self.active.filter(|&index| self.order == [index])
    }

    // Secondary click on a selected card preserves its batch, including the
    // click order and Shift anchor. It never appends an unselected card.
    pub(super) fn context(&self, visible: &[usize], index: usize) -> Option<Self> {
        if !visible.contains(&index) {
            None
        } else if self.order.contains(&index) {
            Some(self.clone())
        } else {
            Some(Self::single(Some(index)))
        }
    }

    pub(super) fn restore(keep: Option<&[String]>, entries: &[Row], visible: &[usize]) -> Self {
        let Some(keys) = keep else {
            return Self::single(visible.first().copied());
        };
        let by_key: HashMap<_, _> = visible.iter().map(|&i| (&entries[i].key, i)).collect();
        let Some(order) = keys
            .iter()
            .map(|key| by_key.get(key).copied())
            .collect::<Option<Vec<_>>>()
        else {
            return Self::default();
        };
        let active = order.last().copied();
        Self {
            order,
            active,
            anchor: active,
        }
    }

    pub(super) fn all(visible: &[usize]) -> Self {
        Self {
            order: visible.to_vec(),
            active: visible.first().copied(),
            anchor: visible.first().copied(),
        }
    }

    pub(super) fn choose(
        mut self,
        visible: &[usize],
        index: usize,
        command: bool,
        shift: bool,
    ) -> Self {
        let Some(pos) = visible.iter().position(|i| *i == index) else {
            return self;
        };
        if shift {
            let from = self
                .anchor
                .and_then(|a| visible.iter().position(|i| *i == a))
                .unwrap_or(pos);
            let range = &visible[from.min(pos)..=from.max(pos)];
            if command {
                let held: HashSet<_> = self.order.iter().copied().collect();
                self.order
                    .extend(range.iter().copied().filter(|i| !held.contains(i)));
            } else {
                self.order = range.to_vec();
            }
            self.active = Some(index);
            self.anchor = Some(visible[from]);
        } else if command {
            if let Some(at) = self.order.iter().position(|i| *i == index) {
                self.order.remove(at);
                self.active = self.order.last().copied();
            } else {
                self.order.push(index);
                self.active = Some(index);
            }
            self.anchor = self.active;
        } else {
            return Self::single(Some(index));
        }
        self
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Batch {
    Star,
    Unstar,
    Reveal,
    Pin,
    Adjust,
    Inspect,
    Stitch,
    Gif,
    Pdf,
    Export,
}

impl Batch {
    #[cfg(target_os = "macos")]
    fn native(self) -> files::BatchAction {
        use files::BatchAction as Op;
        match self {
            Self::Star => Op::Star,
            Self::Unstar => Op::Unstar,
            Self::Reveal => Op::Reveal,
            Self::Pin => Op::Pin,
            Self::Adjust => Op::Adjust,
            Self::Inspect => Op::Inspect,
            Self::Stitch => Op::Stitch,
            Self::Gif => Op::Gif,
            Self::Pdf => Op::Pdf,
            Self::Export => Op::Export,
        }
    }
}

// Recompute at dispatch too. Never silently shorten the user's selection,
// omit a movie, or change the order supplied to Stitch, Compare or PDF.
pub(super) fn available(
    entries: &[Row],
    visible: &[usize],
    selection: &Selection,
    masked: bool,
) -> Vec<Batch> {
    use Batch::*;
    let n = selection.order.len();
    if !(1..=128).contains(&n) {
        return vec![];
    }
    let mut keys = HashSet::with_capacity(n);
    let mut images = true;
    let mut starred = true;
    let mut export = true;
    let mut size = 0u64;
    for &index in &selection.order {
        let Some(row) = entries.get(index) else {
            return vec![];
        };
        if row.is_pin()
            || row.closed
            || row.size == 0
            || !visible.contains(&index)
            || !keys.insert(&row.key)
        {
            return vec![];
        }
        starred &= row.starred;
        images &= row.kind == Kind::Image;
        export &= row.size <= 32 * 1024 * 1024;
        size = size.saturating_add(row.size);
    }
    let mut choices = Vec::new();
    if n > 1 {
        choices.push(if starred { Unstar } else { Star });
    }
    if masked {
        return choices;
    }
    choices.push(Reveal);
    if images && size <= 64 * 1024 * 1024 {
        if n == 1 {
            choices.push(Adjust);
        }
        if n <= 2 {
            choices.push(Inspect);
        }
        if n > 1 {
            choices.push(Stitch);
            choices.push(Gif);
            if n <= 24 {
                choices.push(Pin);
            }
        }
        choices.push(Pdf);
        if export {
            choices.push(Export);
        }
    }
    choices
}

/// Picking more images is a separate command. Inspect on one image must
/// still open the measurement tool immediately.
pub(super) fn pick_options(
    entries: &[Row],
    visible: &[usize],
    selection: &Selection,
    masked: bool,
) -> Vec<Batch> {
    if selection.sole().is_some()
        && available(entries, visible, selection, masked).contains(&Batch::Inspect)
    {
        vec![Batch::Inspect, Batch::Stitch, Batch::Gif]
    } else {
        vec![]
    }
}

impl Panel {
    pub(super) fn choices(&self) -> Vec<Batch> {
        if self.category.pins() {
            return vec![];
        }
        available(&self.entries, &self.visible, &self.selection, self.masked())
    }

    pub(super) fn select(&mut self, next: Selection, cx: &mut Context<Self>) {
        if !self.accept_pick(&next, cx) {
            return;
        }
        if next != self.selection {
            self.clear_menu(cx);
            self.cancel();
            self.selection = next;
            self.view_generation = self.view_generation.wrapping_add(1);
        }
        self.tools_open = false;
        self.message = None;
        cx.notify();
    }

    pub(super) fn select_all(&mut self, generation: u64, window: &Window, cx: &mut Context<Self>) {
        if generation == self.view_generation
            && !self.category.pins()
            && self.menu.is_none()
            && self.current(cx)
            && self.focus.is_focused(window)
            && !self.search.read(cx).is_composing()
        {
            self.select(Selection::all(&self.visible), cx);
        }
    }

    pub(super) fn choose(
        &mut self,
        index: usize,
        command: bool,
        shift: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.visible.contains(&index) {
            return;
        }
        let next = if self.category.pins() {
            Selection::single(Some(index))
        } else {
            self.selection
                .clone()
                .choose(&self.visible, index, command || self.pick.is_some(), shift)
        };
        self.select(next, cx);
    }

    pub(super) fn batch(
        &mut self,
        command: Batch,
        generation: u64,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.selection.sole().is_some() && command != Batch::Reveal && !self.tools_open {
            return;
        }
        self.dispatch_batch(command, generation, window, cx);
    }

    pub(super) fn dispatch_batch(
        &mut self,
        command: Batch,
        generation: u64,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if generation != self.view_generation
            || self.pick.is_some()
            || !self.current(cx)
            || self.pending.is_some()
            || self.menu.is_some()
            || self.search.read(cx).is_composing()
            || !self.choices().contains(&command)
        {
            return;
        }
        #[cfg(any(debug_assertions, test))]
        if self.fixture {
            assert!(self.host.is_none());
            self.message = Some(format!("{command:?} {:?}", self.selection.order));
            cx.notify();
            return;
        }
        if !window.is_window_active() {
            return;
        }
        #[cfg(target_os = "macos")]
        {
            let Some(entries) = self
                .selection
                .order
                .iter()
                .map(|i| match &self.entries[*i].origin {
                    Origin::File(file) => Some(file.clone()),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()
            else {
                return;
            };
            self.message = None;
            let Some(session) = &self.session else { return };
            match session.submit(|| files::perform_batch(&entries, command.native())) {
                Ok(()) => self.pending = Some(Action::Batch(command)),
                Err(error) => self.message = Some(error),
            }
            cx.notify();
        }
    }
}
