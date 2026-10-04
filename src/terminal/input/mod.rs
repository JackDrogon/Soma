//! Pane input parsing: persistent state, dispatch families and pane/terminal replies.

use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::app::paste::paste_get_top;
pub use crate::app::server_client::ClientTheme;
use crate::app::server_client::dispatch_client_tty_output;
use crate::app::tmux::{get_timer, getversion};
pub use crate::command::cmd_find::FindState;
use crate::config::options::{OptionOwner, number as option_number};
use crate::events::{Events, Notification, NotificationData};
use crate::mux::model::{ClientKey, PaneKey};
pub use crate::mux::window::Pane;
use crate::mux::window::PaneFlags;
use crate::platform::base64::{b64_ntop, b64_pton};
use crate::platform::bytes::{ByteWriter, build_c_string, c_string_bytes};
use crate::platform::compat::strtonum::strtonum;
use crate::platform::is_c_space;
use crate::runtime::buffer::Buffer;
use crate::runtime::deadline::{
    DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DeadlineRevision, DueDeadline, InputDeadlineOwner,
};
use crate::terminal::colour::{AnsiColour, Colour, ColourPalette};
pub use crate::terminal::grid::Cell;
use crate::terminal::grid::{CellAttributes, GRID_DEFAULT_CELL};
pub use crate::terminal::screen::{CursorStyle, ProgressBarState};
use crate::terminal::screen::{ScreenMode, screen_set_cursor_style};
use crate::terminal::screen_write::screen_write_stop_sync;
pub(crate) use crate::terminal::screen_write::{InitTtyContext, ScreenWriter, WriterState, WriterTarget};
pub use crate::terminal::tty::TtyCode;
use crate::terminal::tty::{TtyFlags, TtyOutputCommand, TtyPaneStyle};
use crate::terminal::utf8::{Utf8Char, Utf8DecodeStatus};
use core::ffi::CStr;
use std::collections::VecDeque;
use tokio::time::{Duration, Instant};
mod contexts;
mod params;
mod parser;
mod reply_queue;
mod sequence_bytes;
mod string_buffer;
pub(crate) use contexts::InputContexts;
use params::{InputParam, InputParams, param_value};
use parser::*;
pub use parser::{INPUT_BUF_DEFAULT_SIZE, InputParser, InputRequestKind, input_set_buffer_size};
pub(crate) use parser::{InputOwner, InputParserHandle, InputRequestId, input_handle_deadline};
use reply_queue::ReplyQueue;
use string_buffer::InputStringBuffer;
mod sgr;
mod text;
use text::TextAssembler;

pub const INPUT_REQUEST_TIMEOUT: u64 = 500;

pub(crate) use parser::pane::input_reset_pane;
pub(crate) use parser::pane::{input_parse_buffer, input_parse_pane, input_parse_screen};
pub(crate) use parser::reply::{InputReply, input_cancel_requests, input_request_reply};

#[cfg(test)]
pub(crate) mod test_support;
include!("parser_tests.rs");
