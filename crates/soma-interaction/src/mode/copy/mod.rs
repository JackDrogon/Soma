pub(crate) mod commands;
mod copy_argument_spec;
mod copy_command_context;
/// Coordinates copy-mode state changes with drawing, pane input and clipboard effects.
pub mod copy_ctx;
mod copy_cursor;
mod copy_jump;
mod copy_output;
/// Copy-mode display toggles (position header, line numbers) and their repaint requests.
pub mod copy_render_state;
mod copy_search;
/// Copy-mode selection start, extension, edge scrolling and clearing.
pub mod copy_selection;
/// Initializes copy mode and routes its drag and refresh deadlines from tmux `window-copy.c`.
pub mod mode;
/// Copy-mode viewport scrolling, paging and scrollbar interaction from tmux `window-copy.c`.
pub mod scroll;

use soma_ui::mode::copy::{copy_mode_state, interaction};
