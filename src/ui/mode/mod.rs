pub mod buffer;
pub mod client;
pub mod clock;
pub mod copy;
pub mod customize;
pub mod descriptor;
pub mod id;
mod kind;
pub mod list;
mod mode_borrow;
mod mode_ctx;
mod modes;
pub mod panes;
pub(crate) mod state;
pub mod switch;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod tree;
mod window_mode_entry;

pub use kind::ModeKind;
pub use mode_borrow::ModeBorrow;
pub use mode_ctx::ModeCtx;
pub use modes::UnzoomRequest;
pub use modes::{ModeFreed, Modes};
pub use window_mode_entry::WindowModeEntry;

#[cfg(any(test, feature = "test-support"))]
pub(super) mod test_hooks {
    pub use super::client::test_hooks::{build_rows, rows, teardown as client_teardown};
    pub use super::clock::test_hooks::resize as clock_resize;
    pub use super::copy::test_hooks::{append_selected_line, backing_mut, counts};
    pub use super::customize::test_hooks::{binding_tag, new_item, saved_target, snapshot_option};
    pub use super::list::test_hooks::{
        add, build_lines, close, expanded, item_mut, mode_pane_new, mode_tree_new, new_search,
        resize as mode_tree_resize, snapshot_nodes, with_screen, with_screen_mut,
    };
    pub use super::mode_ctx::test_hooks::mode_ctx;
    pub use super::state::test_hooks::new as mode_state_new;
    pub use super::switch::test_hooks::{highlights, item_list, matches, score, set_filter, set_format, text};
    pub use super::tree::test_hooks::{clear_preview_arrows, preview_state};
    pub use super::window_mode_entry::test_hooks::{
        finish_initialization, install_state, new as mode_entry_new, prefix, visible_state,
    };
}
