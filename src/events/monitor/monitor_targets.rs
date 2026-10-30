use bstr::BString;

/// The targets one subscription observes, in `(id, idx)` order.
#[derive(Default)]
pub(super) struct MonitorTargets {
    entries: Vec<MonitorTarget>,
}

/// Which pane or window, in which winlink, a value was observed for.
///
/// Upstream kept two trees keyed on `(pane, idx)` and `(window, idx)`. They
/// differed only in the name of the id, so both orders are this one.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct MonitorTargetKey {
    pub id: u32,
    pub idx: u32,
}

/// One target history entry mirroring `struct monitor_pane` or `struct monitor_window`.
/// The owning subscription keeps it until removal or a sweep discards its generation.
pub(super) struct MonitorTarget {
    pub key: MonitorTargetKey,
    /// Value last reported for this target, absent until the first scan.
    pub last: Option<BString>,
    /// Scan that last refreshed this target; see [`MonitorTargets::sweep`].
    pub generation: u32,
}

impl MonitorTargets {
    /// Borrows target history in numeric ID and winlink-index order.
    #[cfg(test)]
    pub(crate) fn entries(&self) -> &Vec<MonitorTarget> {
        &self.entries
    }

    /// Finds or inserts a target in the order of `monitor_pane_cmp()`/`monitor_window_cmp()`.
    /// Re-observation preserves its value and generation; a new entry starts unseen with no history.
    pub(super) fn observe(&mut self, key: MonitorTargetKey) -> &mut MonitorTarget {
        let slot = match self
            .entries
            .binary_search_by_key(&key, |target| target.key)
        {
            Ok(slot) => slot,
            Err(slot) => {
                self.entries
                    .insert(
                        slot,
                        MonitorTarget {
                            key,
                            last: None,
                            generation: 0,
                        },
                    );
                slot
            }
        };
        &mut self.entries[slot]
    }

    /// Ports `monitor_sweep_all_panes()`/`monitor_sweep_all_windows()`: drops history not reached by this scan.
    pub(super) fn sweep(&mut self, generation: u32) {
        self.entries
            .retain(|target| target.generation == generation);
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(super) mod test_hooks {
    use super::MonitorTargets;

    /// The target keys as `(id, idx)`, in storage order.
    pub fn keys(targets: &MonitorTargets) -> Vec<(u32, u32)> {
        targets
            .entries
            .iter()
            .map(|target| {
                (
                    target
                        .key
                        .id,
                    target
                        .key
                        .idx,
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::MonitorTargets;
    use crate::events::monitor::test_support::key;
    use bstr::BString;
    use std::ptr;

    /// Given reverse-ordered targets, when storage grows and targets recur, then identity and history survive.
    #[test]
    fn growing_target_storage_preserves_order_and_history() {
        // Given
        let mut targets = MonitorTargets::default();
        for id in (0..128).rev() {
            targets
                .observe(key(id, 1))
                .last = Some(BString::from(b"raw-\xff"));
        }

        // When
        targets
            .observe(key(64, 1))
            .generation = 7;

        // Then
        assert_eq!(
            targets
                .entries
                .len(),
            128
        );
        for (id, target) in targets
            .entries
            .iter()
            .enumerate()
        {
            assert!(target.key == key(id as u32, 1), "target {id} changed order");
            assert_eq!(
                target
                    .last
                    .as_ref()
                    .unwrap(),
                b"raw-\xff"
            );
        }
        assert_eq!(
            targets
                .observe(key(64, 1))
                .generation,
            7
        );
    }

    #[test]
    fn targets_are_kept_in_numeric_id_then_index_order() {
        let mut targets = MonitorTargets::default();
        for observed in [key(2, 1), key(1, 3), key(1, 2)] {
            let _ = targets.observe(observed);
        }

        assert_eq!(
            targets
                .entries
                .iter()
                .map(|target| (
                    target
                        .key
                        .id,
                    target
                        .key
                        .idx
                ))
                .collect::<Vec<_>>(),
            [(1, 2), (1, 3), (2, 1)],
        );
    }

    #[test]
    fn observing_a_known_target_keeps_what_it_remembered() {
        let mut targets = MonitorTargets::default();
        let target = targets.observe(key(1, 0));
        target.last = Some(
            b"on"
                .as_slice()
                .into(),
        );
        let first = ptr::from_ref(target);

        let again = targets.observe(key(1, 0));

        assert_eq!(ptr::from_ref(again), first, "a target keeps the address its value lives at");
        assert_eq!(
            again
                .last
                .as_ref()
                .map(|last| last.as_slice()),
            Some(b"on".as_slice())
        );
        assert_eq!(
            targets
                .entries
                .len(),
            1
        );
    }

    #[test]
    fn a_sweep_drops_the_targets_the_scan_did_not_reach() {
        let mut targets = MonitorTargets::default();
        for observed in [key(1, 0), key(2, 0), key(3, 0)] {
            let _ = targets.observe(observed);
        }
        targets
            .observe(key(1, 0))
            .generation = 4;
        targets
            .observe(key(3, 0))
            .generation = 4;

        targets.sweep(4);

        assert_eq!(
            targets
                .entries
                .iter()
                .map(|target| target
                    .key
                    .id)
                .collect::<Vec<_>>(),
            [1, 3],
            "only the targets the current scan refreshed survive it",
        );
    }
}
