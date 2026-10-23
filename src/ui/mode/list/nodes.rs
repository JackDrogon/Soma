use crate::kernel::model_key::{ClientKey, PaneKey, SessionKey, WinLinkKey};

/// Identity of a tree row's object across rebuilds: its typed key, or a mode-specific value.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum ObjectTag {
    /// No object or saved selection.
    None,
    /// A session's generational identity.
    Session(SessionKey),
    /// A window link's generational identity within its session.
    WinLink(WinLinkKey),
    /// A pane's generational identity.
    Pane(PaneKey),
    /// A client's generational identity.
    Client(ClientKey),
    /// A buffer, customize or test mode's existing numeric identity.
    Value(u64),
}

/// Stable identity for a node across arena growth and callback re-entry.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct TreeNodeId(u64);

impl TreeNodeId {
    /// Wraps the node identity allocated by the tree arena.
    pub(crate) fn new(id: u64) -> Self {
        Self(id)
    }
}
