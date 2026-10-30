//! One persistent tmux `input_ctx` parser and its ordered resource lifecycle.

pub(super) mod clipboard_requests;
pub(super) mod colour_requests;
mod input_cell;
mod input_modes;
mod input_parser;
mod input_parser_handle;
mod input_request;
mod input_state;
mod input_terminator;
pub(super) mod pane;
pub(super) mod reply_dispatch;
mod sequence;

pub(super) use input_cell::InputCell;
pub use input_parser::InputOwner;
pub use input_parser::InputParser;
pub use input_parser::Suspend;
pub use input_parser::input_handle_deadline;
pub use input_parser::input_set_buffer_size;
pub use input_parser_handle::InputParserHandle;
pub(super) use input_request::InputRequest;
pub use input_request::InputRequestId;
pub use input_request::InputRequestKind;
pub use input_terminator::InputTerminator;

/// Test hooks written beside the private parser items they reach, gathered for the crate's `test_support`.
#[cfg(any(test, feature = "test-support"))]
pub(super) mod test_hooks {
    pub use super::input_parser::test_hooks::parser_at_ground;
    pub use super::reply_dispatch::test_support::{link_palette_request, queue_reply, reply_queue_is_empty};
}

/// The string buffer's first space, doubled as a string grows.
pub(super) const INPUT_BUF_START: usize = 32;
