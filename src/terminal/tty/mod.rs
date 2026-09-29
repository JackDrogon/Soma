use crate::app::core::CoreHandle;
use crate::app::server::server_clients;
use crate::app::server_client::ClientFlags;
pub use crate::app::server_client::{Client, ClientTheme};
use crate::terminal::tty_keys::MouseEvent;
use std::collections::VecDeque;
use std::ffi::{CStr, CString};
use std::fs::OpenOptions;
use std::io::Write;
use std::mem::MaybeUninit;
use std::os::fd::BorrowedFd;
use std::os::unix::fs::OpenOptionsExt;
use std::ptr;
use std::rc::Rc;
use std::time::Duration;

use crate::platform::opaque::OpaqueBox;
use nix::sys::termios::{
    FlushArg, InputFlags, LocalFlags, OutputFlags, SetArg, SpecialCharacterIndices, Termios,
    tcflush as nix_tcflush, tcgetattr as nix_tcgetattr, tcsetattr as nix_tcsetattr,
};
use tokio::sync::watch;
use tokio::time::Instant;

use crate::app::log::LogBytes;
use crate::app::server_client::{
    TtyClientUpdate, server_client_overlay_visible_ranges, server_client_ranges_is_empty,
    server_client_update_from_tty,
};
use crate::config::options::OptionOwner;
use crate::format::FormatTree;
use crate::mux::model::{ClientKey, PaneKey};
pub use crate::mux::window::{Pane, VisibleRange, VisibleRanges, Window};
pub use crate::platform::libc_bindings::{TIOCGWINSZ, winsize};
use crate::platform::libc_bindings::{ioctl, time};
use crate::platform::xmalloc::xstrdup;
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};
use crate::runtime::flow::{ResourceEpoch, ResourceFlowProducer, TransportProgress};
use crate::runtime::identity::{JobId, ResourceId};
use crate::runtime::io::{IoTaskKind, QuiesceIntent, TaskMetadata};
use crate::terminal::colour::{
    AnsiColour, Colour, ColourPalette, ThemeColour, nearest_palette_index, palette_to_sixteen,
};
pub use crate::terminal::grid::Cell;
use crate::terminal::grid::{CellAttributes, CellFlags, grid_default_cell};
pub use crate::terminal::screen::{CursorStyle, Hyperlinks, ProgressBar, Screen, ScreenMode};
use crate::terminal::style::style_add;
use crate::terminal::tty_acs::{tty_acs_get, tty_acs_needed, tty_acs_reverse_get};
use crate::terminal::tty_draw::{TtyDrawingScreen, tty_draw_line_from};
use crate::terminal::tty_driver::{
    RestorePlan, TtyOutputChunk, TtyOutputSender, TtyRestore, TtyTransport, set_nonblocking, tty_output_channel,
};
use crate::terminal::tty_features::tty_apply_features;
use crate::terminal::tty_keys::{KeyTrie, tty_keys_build, tty_keys_next};
use crate::terminal::tty_term::{
    TermCapValue, TermCaps, TermFlags, tty_term_apply_overrides, tty_term_create, tty_term_string_i,
    tty_term_string_ii, tty_term_string_iii, tty_term_string_s, tty_term_string_ss,
};
use crate::terminal::utf8::Utf8Char;
use crate::ui::status::status_line_size;

mod state;
pub use state::*;
mod transport;
pub(crate) use transport::{TtyDriveOutcome, tty_drive};
pub use transport::{tty_resize, tty_set_size};
mod deadlines;
use deadlines::tty_remove_deadline_owner;
pub(crate) use deadlines::{tty_arm_deadline, tty_cancel_deadline, tty_handle_deadline};
mod context;
pub use context::*;
mod code;
pub use code::*;
mod lifecycle;
pub use lifecycle::{
    tty_close, tty_create_log, tty_free, tty_open, tty_start_tty, tty_stop_tty, tty_update_features,
};
use lifecycle::{tty_start_start_timer, tty_start_timer_expired};
mod requests;
pub use requests::*;
mod output;
pub use output::*;
use output::{is_printable, tty_add, tty_block_timer_expired, tty_put_bytes};
mod cursor;
pub use cursor::*;
use cursor::{
    tty_cursor_pane, tty_cursor_pane_unless_wrap, tty_force_cursor_colour, tty_margin, tty_margin_pane,
    tty_region, tty_region_pane, tty_will_wrap,
};
mod viewport;
pub use viewport::*;
mod clip;
pub use clip::tty_check_overlay_range;
mod commands;
pub use commands::*;
mod colours;
mod defaults;
pub use defaults::*;
mod attributes;
pub use attributes::*;

pub const FORMAT_NOJOBS: i32 = 0x4;
pub const FORMAT_PANE: u32 = 0x80000000;
const TTY_BLOCK_INTERVAL: Duration = Duration::from_micros(100_000);
const TTY_QUERY_TIMEOUT: Duration = Duration::from_secs(5);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::core::CoreOwner;
    use crate::runtime::identity::IoEpoch;

    pub(super) struct Fixture {
        core: CoreOwner,
        tty: Box<Tty>,
    }

    impl Fixture {
        pub(super) unsafe fn new() -> Self {
            let core = crate::app::core::test_core();
            let handle = core.handle();
            let mut client = Box::new(Client::empty());
            client.core_handle = Some(handle);
            client.name = Some(bstr::BString::from(b"tty-deadline-test"));
            let key = handle
                .with_registry(|registry| registry.try_insert_client(client))
                .unwrap_or_else(|_| panic!("test client registry is full"));

            let mut tty = Box::new(Tty::new());
            tty.set_client_identity(handle, key);
            let resource = ResourceId::new(1, 1).expect("test resource identity is nonzero");
            tty.native
                .resource = Some(resource);
            tty.native
                .source = Some(ResourceEpoch::new(resource, IoEpoch::INITIAL));
            Self {
                core,
                tty,
            }
        }

        pub(super) fn handle(&self) -> crate::app::core::CoreHandle {
            self.core
                .handle()
        }

        pub(super) fn core(&self) -> &CoreOwner {
            &self.core
        }

        pub(super) fn tty(&self) -> &Tty {
            &self.tty
        }

        pub(super) fn tty_mut(&mut self) -> &mut Tty {
            &mut self.tty
        }

        pub(super) fn owner(&self) -> DeadlineOwner {
            DeadlineOwner::Tty {
                resource: self
                    .tty
                    .native
                    .resource
                    .expect("test TTY has no resource"),
                epoch: self
                    .tty
                    .native
                    .source
                    .expect("test TTY has no source")
                    .epoch(),
            }
        }

        pub(super) fn tty_ptr(&mut self) -> *mut Tty {
            &raw mut *self.tty
        }
    }
}
