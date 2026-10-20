//! Window-owned layout trees and pane geometry orchestration, ported from tmux `layout.c`.

pub mod custom;
mod layout_arguments;
mod layout_resize_rules;
mod layout_tree;
mod preset_layout;

pub use layout_arguments::LayoutArguments;
pub(crate) use layout_resize_rules::LayoutResizeRules;
pub use layout_tree::{LayoutTree, layout_floating_pane, layout_print_tree};
pub use layout_tree::{PaneFixPolicy, layout_invalidate_scene};
pub use layout_tree::{
    allocate_floating_split, allocate_tiled_split, layout_floating_args_parse, layout_insert_tile,
    layout_remove_tile, layout_resize_floating_pane, layout_resize_floating_pane_to,
    layout_resize_pane_to_change, parse_floating_split, parse_tiled_split,
};
pub use layout_tree::{
    step_layout_assign_pane, step_layout_close_pane, step_layout_init, step_layout_resize,
    step_layout_resize_layout, step_layout_resize_pane, step_layout_spread_out,
};
pub use preset_layout::{
    PresetSelection, next_preset_layout, preset_layout_index, previous_preset_layout, step_layout_set_select,
};

#[cfg(test)]
pub(crate) mod test_support {
    pub(super) use crate::mux::test_support::pane_window;
    pub(crate) use crate::mux::test_support::split_window;
}
