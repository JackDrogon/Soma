use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::app::paste::{paste_get_top, paste_set_bytes};
use crate::app::tmux::get_timer;
use crate::platform::bytes::{ByteWriter, build_c_string_or_fatal, c_string_bytes, try_build_bytes};
use crate::platform::compat::strtonum::strtonum;
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DueDeadline};
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::screen_write_strlen;
use crate::terminal::style::style_apply;
pub use crate::terminal::tty::TtyCommandContext;
use crate::terminal::tty_acs::tty_acs_get;
use crate::terminal::tty_keys::MouseEvent;
use crate::ui::status::status_message_set;
use bstr::{BStr, BString, ByteSlice};
use std::cell::RefCell;
use std::ffi::{CStr, CString};
use std::ptr;
use std::rc::Rc;
use std::time::Duration;
use tokio::time::Instant;

use crate::command::arguments::Args;
pub use crate::command::arguments::ArgumentParseSpec;
use crate::command::arguments::args_parse;
use crate::command::cmd::{CmdFlow, CmdResult};
use crate::command::cmd_queue::{QueueItemBatch, QueueItemId};
use crate::config::options::{OptionOwner, number as option_number, string as option_string};
pub use crate::format::FormatTree;
use crate::format::draw::format_draw;
use crate::format::{format_grid_hyperlink, format_grid_line, format_grid_word};
use crate::geometry::Point;
use crate::mux::model::{ClientKey, PaneKey, SessionKey};

pub use crate::mux::window::Pane;
use crate::mux::window::{
    ModeCommandArgs, ModeCtx, ModeId, ModeInitArgs, ModeStateScreen, WindowModeDescriptor,
    window_pane_reset_mode, window_pane_scrollbar_redraw, window_pane_scrollbar_show, window_set_active_pane,
};
use crate::terminal::colour::Colour;
use crate::terminal::grid::{
    Cell, CellAttributes, CellFlags, Grid, GridFlags, Line, LineFlags, grid_default_cell,
};
use crate::terminal::grid_reader::GridReader;
pub use crate::terminal::input::InputParser;
use crate::terminal::input::{InputOwner, input_parse_screen};
pub use crate::terminal::screen::Screen;
use crate::terminal::screen::{ModeKeys, Selection};
use crate::terminal::utf8::Utf8Char;

use crate::process::job::{JobCallbacks, job_run};

use crate::events::{Events, Notification, NotificationData};
pub use crate::platform::libc_bindings::u_int;

mod backing;
mod commands;
mod context;
mod copy_out;
mod grid_text;
mod job;
mod jump;
mod mode;
mod movement;
mod render;
mod scroll;
mod search;
mod selection;
mod state;
mod value_types;

use backing::CopyBacking;
pub use commands::*;
use context::CopyCtx;
use copy_out::*;
use grid_text::GridText;
use jump::*;
pub use mode::*;
use movement::*;
pub use render::*;
pub use scroll::*;
use search::*;
pub use selection::*;
pub use state::*;
pub use value_types::*;
