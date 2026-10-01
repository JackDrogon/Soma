use super::PaneResize;
use std::collections::VecDeque;

/// PTY size transitions, including the intermediate resize needed when a batch returns to its start.
#[derive(Default)]
pub(super) struct PaneResizes {
    pending: VecDeque<PaneResize>,
}

impl PaneResizes {
    pub(super) fn push(&mut self, resize: PaneResize) {
        self.pending
            .push_back(resize);
    }

    pub(super) fn is_empty(&self) -> bool {
        self.pending
            .is_empty()
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &PaneResize> {
        self.pending
            .iter()
    }

    pub(super) fn clear(&mut self) {
        self.pending
            .clear();
    }

    pub(super) fn take_next(&mut self) -> Option<(PaneResize, bool)> {
        let first = self
            .pending
            .front()
            .copied()?;
        if self
            .pending
            .len()
            == 1
        {
            let resize = self
                .pending
                .pop_front()
                .expect("pending resize disappeared");
            return Some((resize, false));
        }

        let last = self
            .pending
            .back()
            .copied()
            .expect("pending resize disappeared");
        if last.size() != first.old_size() {
            self.pending
                .clear();
            return Some((last, false));
        }

        let previous = self.pending[self
            .pending
            .len()
            - 2];
        self.pending
            .clear();
        self.pending
            .push_back(last);
        Some((previous, true))
    }
}
