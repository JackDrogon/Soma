use std::mem;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use nix::errno::Errno;
use tokio::time::Instant;

use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::config::options::{OptionOwner, number as option_number};
use crate::format::draw::format_draw;
use crate::geometry::Point;
use crate::mux::layout::layout_fix_panes;
use crate::mux::model::{ClientKey, PaneKey};

use crate::mux::window::{Pane, PaneFlags, VisibleRange, window_pane_scrollbar_redraw, window_pane_send_resize};
use crate::mux::window_visible::{window_position_is_visible, window_visible_ranges};
use crate::platform::bytes::{ByteWriter, c_string_bytes, try_build_bytes};
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, DueDeadline, ModeInstance};
use crate::runtime::identity::JobId;
use crate::terminal::colour::{Colour, ColourPalette};
use crate::terminal::grid::{Cell, CellAttributes, CellFlags, Grid, GridFlags, LineFlags, grid_default_cell};
use crate::terminal::screen::{Screen, ScreenMode};
use crate::terminal::tty::{
    TtyCommand, TtyCommandContext, TtyCommandTarget, TtyContextFlags, TtyPaneStyle, TtyViewport,
};
use crate::terminal::tty_acs::{tty_acs_double_borders, tty_acs_heavy_borders, tty_acs_rounded_borders};
use crate::terminal::utf8::{Utf8Char, Utf8DecodeStatus};
use crate::terminal::utf8_combined::{
    HangulJamoState, hanguljamo_check_state, utf8_has_zwj, utf8_is_hangul_filler, utf8_is_vs, utf8_is_zwj,
    utf8_should_combine,
};
use crate::ui::menu::{BoxLines, Menu};

mod border;
pub use border::{screen_write_hline, screen_write_vline};
mod target;
pub(crate) use target::{InitTtyContext, PopupWriterTarget, WriterTarget};
mod writer;
pub use writer::{ScreenWriter, WriterState};
mod synchronized_output;
use synchronized_output::DirtyRows;
pub(crate) use synchronized_output::screen_write_handle_synchronized_output_due;
pub(crate) use synchronized_output::screen_write_start_sync;
pub use synchronized_output::{screen_write_clear_dirty, screen_write_stop_sync};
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
use border::{CELL_LD, CELL_LR, CELL_LU, CELL_RD, CELL_RU, CELL_UD, border_cell, screen_write_box_border_set};
pub use menu::{draw_menu, screen_write_box};
use scroll_state::{CollectedScroll, ScrollRegion, region_rows};
mod message;
pub(crate) use message::screen_write_strlen;
use message::{MessageUnit, MessageUnits, build_message, crosses_column_bound, prints_as_one_column};
#[cfg(test)]
pub(crate) mod test_support;

fn empty_tty_context() -> TtyCommandContext {
    TtyCommandContext::default()
}
