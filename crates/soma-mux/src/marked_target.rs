use soma_id::model_key::{PaneKey, SessionKey, WinLinkKey};
use soma_id::resolved_target::ResolvedTarget;

use crate::window::win_link::WinLink;

/// Mux-owned, non-retaining marked target, independent of command lookup policy.
/// Partial and stale relationships remain stored until an existing mark update clears them.
#[derive(Clone, Copy)]
pub struct MarkedTarget {
    target: ResolvedTarget,
}

impl MarkedTarget {
    /// Preserves the initial zero index; clearing a mark instead leaves the index absent.
    pub(crate) const EMPTY: Self = Self::new(ResolvedTarget::ZEROED);

    /// Stores exactly the supplied data without resolving, retaining or validating objects.
    pub const fn new(target: ResolvedTarget) -> Self {
        Self {
            target,
        }
    }

    /// Copies the stored target, including partial or stale keys, without retaining model storage.
    pub fn snapshot(&self) -> ResolvedTarget {
        self.target
    }

    /// Clears identities and the index without querying model storage.
    pub(crate) fn clear(&mut self) {
        self.target = ResolvedTarget {
            index: None,
            ..Self::EMPTY.target
        };
    }

    /// Stored non-retaining session identity, or `None`; liveness is checked separately.
    pub fn session_key(&self) -> Option<SessionKey> {
        self.target
            .session
    }

    /// Stored non-retaining link identity, or `None`; it need not resolve to a live link.
    pub fn winlink_key(&self) -> Option<WinLinkKey> {
        self.target
            .winlink
    }

    /// Stored non-retaining pane identity, or `None`; it does not imply a valid marked target.
    pub fn pane_key(&self) -> Option<PaneKey> {
        self.target
            .pane
    }

    /// Replaces only the link identity during existing link and renumber operations.
    pub fn set_winlink(&mut self, winlink: Option<&WinLink>) {
        self.target
            .winlink = winlink.and_then(WinLink::key);
    }
}

#[cfg(test)]
mod tests {
    use std::mem::needs_drop;

    use soma_slots::slot_map::SlotMap;

    use super::*;

    #[test]
    fn marked_snapshots_preserve_partial_keys_and_indices_without_retaining_owners() {
        assert!(!needs_drop::<MarkedTarget>());
        assert_eq!(
            MarkedTarget::EMPTY
                .snapshot()
                .index,
            Some(0)
        );
        let mut panes = SlotMap::<PaneKey, ()>::new();
        for _ in 0..6 {
            let pane = panes.insert(());
            panes.remove(pane);
        }
        let pane = panes.insert(());
        for index in [None, Some(i32::MIN), Some(-1), Some(0), Some(i32::MAX)] {
            let target = ResolvedTarget {
                session: None,
                winlink: None,
                window: None,
                pane: Some(pane),
                index,
            };
            let marked = MarkedTarget::new(target);
            assert_eq!(marked.snapshot(), target);
            let mut cleared = marked;
            cleared.clear();
            assert_eq!(marked.snapshot(), target, "clearing a copy changed the stored identities");
            assert_eq!(
                cleared.snapshot(),
                ResolvedTarget {
                    pane: None,
                    index: None,
                    ..target
                }
            );
        }
    }
}
