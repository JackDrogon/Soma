//! The identities a target lookup resolved to (tmux `struct cmd_find_state`), shared by the command queue, the
//! marked target and everything that runs a command against a target.

use crate::model_key::{PaneKey, SessionKey, WinLinkKey, WindowKey};

/// Identity snapshot of a target, including partial or stale relationships.
///
/// Copying this value neither retains nor validates registry objects. Each
/// absent part and the index (including a negative value) remain as observed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolvedTarget {
    /// Session context observed during lookup, without retaining its registry entry.
    pub session: Option<SessionKey>,
    /// Session-specific link to the selected window, if one was resolved.
    pub winlink: Option<WinLinkKey>,
    /// Shared window identity observed during lookup.
    pub window: Option<WindowKey>,
    /// Pane identity observed during lookup, if a pane was selected.
    pub pane: Option<PaneKey>,
    /// Requested window index, which may be present even when no window exists there.
    pub index: Option<i32>,
}

impl ResolvedTarget {
    /// A cleared target: no identities and no selected window index.
    pub const EMPTY: Self = Self {
        session: None,
        winlink: None,
        window: None,
        pane: None,
        index: None,
    };

    /// A zero-initialized target state: no parts, but index 0. Clearing a target
    /// instead leaves the index absent, so this is not the all-`None` value.
    pub const ZEROED: Self = Self {
        session: None,
        winlink: None,
        window: None,
        pane: None,
        index: Some(0),
    };
}

#[cfg(test)]
mod tests {
    use std::mem::needs_drop;

    use soma_slots::slot_map::SlotMap;

    use super::ResolvedTarget;
    use crate::model_key::PaneKey;

    #[test]
    fn cleared_and_zeroed_targets_keep_distinct_indices() {
        assert_eq!(ResolvedTarget::EMPTY.index, None);
        assert_eq!(ResolvedTarget::ZEROED.index, Some(0));
        assert_ne!(ResolvedTarget::EMPTY, ResolvedTarget::ZEROED);
    }

    #[test]
    fn partial_snapshots_are_copyable_data_without_owners() {
        assert!(!needs_drop::<ResolvedTarget>());
        let mut panes = SlotMap::<PaneKey, ()>::new();
        let pane = panes.insert(());
        for index in [None, Some(i32::MIN), Some(-1), Some(0), Some(i32::MAX)] {
            let target = ResolvedTarget {
                session: None,
                winlink: None,
                window: None,
                pane: Some(pane),
                index,
            };
            let mut copied = target;
            copied.pane = None;
            copied.index = Some(42);

            assert_eq!((target.session, target.winlink, target.window), (None, None, None));
            assert_eq!(target.pane, Some(pane));
            assert_eq!(target.index, index);
            assert_eq!(copied.pane, None);
            assert_eq!(copied.index, Some(42));
        }
    }
}
