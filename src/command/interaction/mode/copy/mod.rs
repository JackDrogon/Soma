pub(crate) mod commands;
mod copy_argument_spec;
mod copy_command_context;
mod copy_ctx;
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod test_hooks {
    pub use super::copy_ctx::test_hooks::queue_copy_job;
}
mod copy_cursor;
mod copy_jump;
mod copy_output;
mod copy_render_state;
mod copy_search;
pub(crate) mod copy_selection;
pub(crate) mod mode;
mod scroll;

use crate::ui::mode::copy::{copy_mode_state, interaction};

pub(crate) use copy_render_state::window_copy_set_line_numbers;
pub(crate) use copy_selection::{window_copy_drag_release, window_copy_drag_update, window_copy_start_drag};
pub use mode::window_copy_handle_deadline;
pub use scroll::{window_copy_pagedown, window_copy_pageup, window_copy_scroll};
