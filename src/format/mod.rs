pub mod draw;
pub mod fuzzy;
pub mod json;
pub mod regsub;

mod arithmetic;
mod callbacks;
mod entries;
mod expand;
mod jobs;
mod lookup;
mod loops;
mod modifiers;
mod replace;
mod syntax;
mod text;
mod time;
mod tree;
mod types;
mod value;

#[cfg(test)]
pub(crate) mod test_support;

use callbacks::*;
pub use entries::*;
pub(crate) use expand::*;
pub use jobs::*;
pub(crate) use loops::*;
use modifiers::*;
pub use syntax::*;
pub use text::*;
pub use time::*;
pub use tree::FormatTree;
pub(crate) use types::FormatContext;
pub use types::*;
use value::*;

use crate::app::core::{CoreState, FormatStartRequest, StartRequestId};
use crate::app::log::{LogBytes, log_get_level};
use crate::app::paste::{PasteBuffer, paste_get_top, paste_make_sample};
use crate::app::server::{marked_pane_state, server_check_marked};
pub use crate::app::server_client::Client;
use crate::app::server_client::server_client_get_flags;
use crate::app::tmux::{get_timer, getversion, sig2name};
use crate::command::arguments::args_escape;
use crate::command::cmd::cmd_stringify_words;
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_queue::QueueItemId;
use crate::mux::layout_custom::layout_dump;
use crate::platform::account::user_name;
use crate::platform::fnmatch;
use crate::terminal::colour::Colour;
use crate::terminal::tty::{TtyFlags, TtyPaneStyle};
use crate::terminal::tty_features::{tty_feature_present, tty_get_features};
use crate::terminal::tty_keys::MouseEvent;
use crate::terminal::tty_term::{TermFlags, tty_term_has_name};
use crate::ui::window_buffer::window_buffer_mode;
use crate::ui::window_client::window_client_mode;
use crate::ui::window_copy::{window_copy_get_hyperlink, window_copy_get_line, window_copy_get_word};
use crate::ui::window_tree::window_tree_mode;
use std::ffi::{CStr, CString};
use std::ptr;
use std::sync::OnceLock;

use crate::format::draw::{format_trim_left, format_trim_right, format_width};
use crate::format::fuzzy::fuzzy_match;
use crate::format::regsub::regsub;
use crate::mux::names::parse_window_name;
pub use crate::mux::session::Session;
use crate::mux::window::PaneFlags;

pub use crate::mux::window::{Pane, WinLink, Window};
use crate::mux::window::{window_pane_mode, window_pane_search};
use crate::process::proc::proc_get_peer_uid;
use crate::terminal::grid::{
    Cell, CellFlags, Grid, HISTORY_CELL_BYTES, HISTORY_EXTENDED_CELL_BYTES, HISTORY_LINE_BYTES, LineFlags,
};
pub use crate::terminal::screen::Screen;
use crate::terminal::screen::ScreenMode;
pub use crate::terminal::screen::{CursorStyle, ProgressBarState};
use crate::terminal::style::RangeType;
pub use crate::terminal::tty::TtyCode;
use crate::terminal::utf8::Utf8Char;
pub use crate::ui::sort::{SortCriteria, SortOrder};

use crate::config::options::{
    OptionFlags, OptionOwner, OptionStore, number as option_number, string as option_string,
};

use crate::mux::model::{
    ClientKey, FormatJobKey, FormatJobScope, ModelRegistry, PaneKey, SessionKey, WinLinkKey, WindowKey,
};
use crate::platform::bytes::{ByteWriter, build_c_string_or_fatal, c_string_bytes, try_build_bytes};
use crate::platform::compat::strtonum::strtonum;
use crate::platform::osdep_linux::{osdep_get_cwd, osdep_get_name};
use crate::process::job::{JobCallbacks, JobRequest, job_run};
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, DueDeadline};
use crate::runtime::identity::JobId;
use bstr::{BStr, BString, ByteSlice};
use std::time::Duration;
use tokio::time::Instant;
