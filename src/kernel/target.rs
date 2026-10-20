//! Non-owning target relationships shared across contexts.

use crate::kernel::model_key::{PaneKey, SessionKey, WinLinkKey, WindowKey};

/// What a target names, which decides how a bare name is read (tmux
/// `enum cmd_find_type`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    Pane,
    Window,
    Session,
}

bitflags::bitflags! {
    /// How a target is looked up (tmux `CMD_FIND_*`; the bit values are tmux's).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct FindFlags: u32 {
        /// Among equally good sessions, prefer one without clients.
        const PREFER_UNATTACHED = 0x1;
        /// Report no error when the lookup fails.
        const QUIET = 0x2;
        /// The target is a window index that need not exist yet.
        const WINDOW_INDEX = 0x4;
        /// Resolve relative to the marked pane, when there is one.
        const DEFAULT_MARKED = 0x8;
        /// Match the session name exactly (a leading `=`).
        const EXACT_SESSION = 0x10;
        /// Match the window name exactly (a leading `=`).
        const EXACT_WINDOW = 0x20;
        /// A failed lookup is not an error; implies [`FindFlags::QUIET`].
        const CAN_FAIL = 0x40;
    }
}

/// Identity snapshot of a target, including partial or stale relationships.
///
/// Copying this value neither retains nor validates registry objects. Each
/// absent part and the index (including a negative value) remain as observed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolvedTarget {
    pub session: Option<SessionKey>,
    pub winlink: Option<WinLinkKey>,
    pub window: Option<WindowKey>,
    pub pane: Option<PaneKey>,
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
    use super::ResolvedTarget;
    use crate::kernel::model_key::PaneKey;
    use crate::kernel::slots::GenerationalKey;
    use std::mem::needs_drop;

    #[test]
    fn cleared_and_zeroed_targets_keep_distinct_indices() {
        assert_eq!(ResolvedTarget::EMPTY.index, None);
        assert_eq!(ResolvedTarget::ZEROED.index, Some(0));
        assert_ne!(ResolvedTarget::EMPTY, ResolvedTarget::ZEROED);
    }

    #[test]
    fn partial_snapshots_are_copyable_data_without_owners() {
        assert!(!needs_drop::<ResolvedTarget>());
        let pane = PaneKey::from_parts(1, 7).unwrap();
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
