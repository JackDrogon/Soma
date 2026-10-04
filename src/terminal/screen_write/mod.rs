use std::mem;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use tokio::time::Instant;

use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::config::options::{OptionOwner, number as option_number};
use crate::format::draw::format_draw;
use crate::geometry::Point;
use crate::mux::layout::layout_fix_panes;
use crate::mux::model::{ClientKey, PaneKey};

use crate::mux::window::{PaneFlags, VisibleRange};
use crate::mux::window_visible::{window_position_is_visible, window_visible_ranges};
use crate::platform::bytes::{ByteWriter, build_bytes, c_string_bytes};
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, DueDeadline, ModeInstance};
use crate::runtime::identity::JobId;
use crate::terminal::colour::{Colour, ColourPalette};
use crate::terminal::grid::{Cell, CellAttributes, CellFlags, GRID_DEFAULT_CELL, Grid, GridFlags, LineFlags};
use crate::terminal::screen::{Screen, ScreenMode};
use crate::terminal::tty::{
    TtyCommand, TtyCommandContext, TtyCommandTarget, TtyContextFlags, TtyPaneStyle, TtyViewport,
};
use crate::terminal::utf8::{Utf8Char, Utf8DecodeStatus};
use crate::terminal::utf8_combined::{HangulJamoState, hanguljamo_check_state, should_combine};
use crate::ui::menu::{BoxLines, Menu};

mod border;
pub use border::BorderCellType;
mod target;
pub(crate) use target::{InitTtyContext, PopupWriterTarget, WriterTarget};
mod writer;
pub use writer::{ScreenWriter, WriterState};
mod writer_screen;
pub(crate) use writer_screen::WriterScreen;
mod synchronized_output;
use synchronized_output::DirtyRows;
pub(crate) use synchronized_output::screen_write_handle_synchronized_output_due;
pub(crate) use synchronized_output::screen_write_stop_sync;
mod tty_dispatch;
pub(crate) use tty_dispatch::screen_write_handle_offset_due;
use tty_dispatch::{Redraw, TtyDispatch, visible_width};
mod collect;
pub use collect::WriteLine;
use collect::{CollectBuffer, CollectKind};
mod flush;
use flush::FlushState;
mod menu;
mod scroll_state;
use border::border_cell;
pub use menu::draw_menu;
use scroll_state::{CollectedScroll, ScrollRegion};
mod message;
pub(crate) use message::screen_write_strlen;
use message::{MessageUnit, MessageUnits, build_message, crosses_column_bound, prints_as_one_column};
fn empty_tty_context() -> TtyCommandContext {
    TtyCommandContext::default()
}

#[cfg(test)]
pub(crate) mod test_support;
