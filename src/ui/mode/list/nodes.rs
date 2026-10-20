use std::ptr;

/// Mode-tree tags preserve object address identity across row rebuilds, not registry key numbering.
pub(crate) fn object_tag<T>(object: &T) -> u64 {
    ptr::from_ref(object).expose_provenance() as u64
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
