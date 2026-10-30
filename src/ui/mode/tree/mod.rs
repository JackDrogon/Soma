#[cfg(test)]
mod test_support;
pub mod window_tree_item;
pub mod window_tree_mode_state;

pub use window_tree_item::WindowTreeItem;
pub use window_tree_mode_state::WINDOW_TREE_MODE;

#[cfg(any(test, feature = "test-support"))]
pub(super) mod test_hooks {
    pub use super::window_tree_mode_state::test_hooks::{clear_preview_arrows, preview_state};
}
