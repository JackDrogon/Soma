//! Window-owned layout trees and pane geometry orchestration, ported from tmux `layout.c`.

pub mod custom;
/// Lazy numeric and percentage argument reads for pane layout operations.
pub mod layout_arguments;
pub(crate) mod layout_resize_rules;
pub mod layout_tree;
/// Named preset arrangements and selection order, ported from tmux's `layout-set.c`.
pub mod preset_layout;
