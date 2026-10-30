pub mod mode_tree;
mod nodes;
mod pane_identity;
mod preview;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod tree_continuations;
pub(crate) mod tree_draw;
pub mod tree_help;
mod tree_item;
mod tree_mode;
pub mod tree_model;

pub use mode_tree::ModeTree;
pub use mode_tree::TreePromptSpec;
pub use nodes::{ObjectTag, TreeNodeId};
pub use pane_identity::ModePane;
pub use preview::ModeTreePreviewMode;
pub use tree_draw::TreeDraw;
pub use tree_item::TreeItem;
pub use tree_mode::{LinkSwap, ModeTreeHelp, TreeMode};
pub(crate) use tree_model::literal_matches;

#[cfg(any(test, feature = "test-support"))]
pub(super) mod test_hooks {
    pub use super::mode_tree::test_hooks::{
        add, build_lines, close, new as mode_tree_new, resize, with_screen, with_screen_mut,
    };
    pub use super::pane_identity::test_hooks::new as mode_pane_new;
    pub use super::tree_model::test_hooks::{expanded, item_mut, new_search, snapshot_nodes};
}
