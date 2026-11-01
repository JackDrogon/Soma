/// Menu rows, input policies and window installation steps ported from tmux's menu implementation.
pub mod menu;
/// Owned command submissions carrying a selected menu row's target and opening input.
pub mod menu_commands;
pub(crate) mod menu_draw;
/// Installed menu ownership, drawing state and one-shot completion data.
pub mod menu_state;
