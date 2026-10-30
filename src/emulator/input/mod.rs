//! Pane input parsing: persistent state, dispatch families and pane/terminal replies.

pub use crate::emulator::screen::{CursorStyle, ProgressBarState};
pub(crate) use crate::emulator::screen_write::InitDrawingContext;
pub use crate::emulator::screen_write::{ScreenWriter, WriterState, WriterTarget};
mod input_contexts;
mod input_string_buffer;
mod params;
mod parser;
mod reply_queue;
pub(crate) use input_contexts::InputContexts;
pub use parser::input_set_buffer_size;
pub use parser::{InputOwner, InputParserHandle, InputRequestId, Suspend, input_handle_deadline};
pub use parser::{InputParser, InputRequestKind};
mod sgr;
mod text_assembler;

pub const INPUT_REQUEST_TIMEOUT: u64 = 500;

pub use parser::pane::input_reset_pane;
pub use parser::pane::{input_parse_buffer, input_parse_screen};
pub use parser::reply_dispatch::{InputReply, input_cancel_requests, input_request_reply};
/// The parser's test hooks, reached by the crate's `test_support` (the parser module itself stays private).
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod test_hooks {
    pub use super::parser::test_hooks::{
        link_palette_request, parser_at_ground, queue_reply, reply_queue_is_empty,
    };
}
