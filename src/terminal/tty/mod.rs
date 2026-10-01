use crate::app::core::CoreHandle;
use crate::app::server_client::ClientFlags;
pub use crate::app::server_client::{Client, ClientTheme};
use crate::terminal::tty_keys::MouseEvent;
use std::collections::VecDeque;
use std::ffi::CStr;
use std::fs::OpenOptions;
use std::io::Write;
use std::os::fd::BorrowedFd;
use std::os::unix::fs::OpenOptionsExt;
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
use crate::app::server_client::{TtyClientUpdate, server_client_ranges_is_empty, server_client_update_from_tty};
use crate::config::options::OptionOwner;
use crate::format::FormatTree;
use crate::mux::model::{ClientKey, PaneKey};
pub use crate::mux::window::{Pane, VisibleRange, VisibleRanges};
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
use crate::terminal::tty_acs::tty_acs_reverse_get;
use crate::terminal::tty_draw::{TtyDrawingScreen, tty_draw_line};
use crate::terminal::tty_driver::{
    RestorePlan, TtyOutputChunk, TtyOutputSender, TtyRestore, TtyTransport, set_nonblocking, tty_output_channel,
};
use crate::terminal::tty_features::tty_apply_features;
use crate::terminal::tty_keys::{KeyTrie, TtyKeys};
use crate::terminal::tty_term::{
    TermCapValue, TermCaps, TermFlags, tty_term_create, tty_term_string_i, tty_term_string_ii,
    tty_term_string_iii, tty_term_string_s, tty_term_string_ss,
};
use crate::terminal::utf8::Utf8Char;

#[path = "tty.rs"]
mod terminal;
pub use terminal::*;
pub(crate) use terminal::{TtyClient, TtyDriveOutcome, TtyDriver, TtyNativeLifecycle};

pub const FORMAT_NOJOBS: i32 = 0x4;
pub const FORMAT_PANE: u32 = 0x80000000;
const TTY_BLOCK_INTERVAL: Duration = Duration::from_micros(100_000);
const TTY_QUERY_TIMEOUT: Duration = Duration::from_secs(5);

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::app::core::CoreOwner;
    use crate::runtime::identity::IoEpoch;

    pub(crate) struct Fixture {
        core: CoreOwner,
        tty: Box<Tty>,
    }

    impl Fixture {
        pub(crate) fn new() -> Self {
            let core = crate::app::core::test_core();
            let handle = core.handle();
            let mut client = Box::new(Client::empty());
            client.core_handle = Some(handle);
            client.name = Some(bstr::BString::from(b"tty-deadline-test"));
            let key = core
                .with_registry_mut(|registry| registry.try_insert_client(client))
                .unwrap_or_else(|_| panic!("test client registry is full"));

            let mut tty = Box::new(Tty::new());
            tty.set_client_identity(handle, key);
            let resource = ResourceId::new(1, 1).expect("test resource identity is nonzero");
            tty.native
                .resource = Some(resource);
            tty.native
                .source = Some(ResourceEpoch::new(resource, IoEpoch::INITIAL));
            core.with_registry_mut(|registry| {
                let terminal = &mut registry
                    .client_mut(key)
                    .unwrap()
                    .tty;
                terminal.set_client_identity(handle, key);
                terminal
                    .native
                    .resource = tty
                    .native
                    .resource;
                terminal
                    .native
                    .source = tty
                    .native
                    .source;
            });
            Self {
                core,
                tty,
            }
        }

        pub(crate) fn core(&self) -> &CoreOwner {
            &self.core
        }

        pub(crate) fn client_key(&self) -> ClientKey {
            self.tty
                .client_key()
        }

        pub(crate) fn with_tty<R>(
            &mut self,
            use_tty: impl FnOnce(&crate::app::core::CoreState, &mut Tty) -> R,
        ) -> R {
            use_tty(&self.core, &mut self.tty)
        }

        pub(crate) fn tty(&self) -> &Tty {
            &self.tty
        }

        /// Borrows registered terminal fields for key/deadline setup and state assertions only.
        pub(crate) fn with_registered_tty<R>(&self, use_tty: impl FnOnce(&mut Tty) -> R) -> R {
            self.core
                .with_registry_mut(|registry| {
                    use_tty(
                        &mut registry
                            .client_mut(
                                self.tty
                                    .client_key(),
                            )
                            .unwrap()
                            .tty,
                    )
                })
        }

        pub(crate) fn tty_mut(&mut self) -> &mut Tty {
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
    }
}
