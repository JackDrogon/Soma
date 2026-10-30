mod message_log;
pub mod prompt_spec;
mod status_line;
pub mod view;

pub use message_log::MessageLog;
pub use status_line::StatusLine;
pub use status_line::{
    format_handle_cycle_due, status_handle_deadline, status_message_plain, status_message_set,
};

#[cfg(any(test, feature = "test-support"))]
pub(super) mod test_hooks {
    pub use super::status_line::test_hooks::is_base_screen_active;
    pub use super::view::test_hooks::{redraw, redraw_prompt};
}
