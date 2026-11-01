/// Tree-mode facade that dispatches callbacks without retaining presentation-state borrows.
pub mod mode_tree;
/// Stable tree-node identities and typed object tags preserved across rebuilds.
pub mod nodes;
/// Non-owning identity of the pane hosting a tree, with an empty form for standalone fixtures.
pub mod pane_identity;
/// Policies for dividing the mode screen between list rows and preview content.
pub mod preview;
/// Standalone tree fixtures and observations of retained mode identity for tests.
#[cfg(test)]
pub(crate) mod test_fixtures;
/// Exact tree shares retained until queued continuations execute or are cancelled.
pub mod tree_continuations;
/// Row and preview rendering with separate, short-lived screen leases.
pub mod tree_draw;
/// Shared navigation help and mode-specific additions rendered in a centered overlay.
pub mod tree_help;
/// Mode-specific row payloads shared or copied independently of tree-node storage.
pub mod tree_item;
/// Callback contracts for tree modes and their approved link swaps and help text.
pub mod tree_mode;
/// Callback-free tree storage, visible rows, cursor movement and search traversal from C `mode-tree.c`.
pub mod tree_model;
