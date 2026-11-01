//! Pane input parsing: persistent state, dispatch families and pane/terminal replies.

pub(crate) mod input_contexts;
mod input_string_buffer;
mod params;
pub mod parser;
mod reply_queue;
mod sgr;
mod text_assembler;

/// Age limit in milliseconds for unanswered terminal queries and deferred replies.
pub const INPUT_REQUEST_TIMEOUT: u64 = 500;
