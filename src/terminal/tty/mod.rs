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

use rustix::termios::{
    InputModes, LocalModes, OptionalActions, OutputModes, QueueSelector, SpecialCodeIndex, Termios, tcflush,
    tcgetattr,
};
use tokio::sync::watch;
use tokio::time::Instant;

use crate::app::log::LogBytes;
use crate::app::server_client::{ClientView, TtyClientUpdate};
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
use crate::terminal::grid::{CellAttributes, CellFlags, GRID_DEFAULT_CELL};
pub use crate::terminal::screen::{CursorStyle, Hyperlinks, ProgressBar, Screen, ScreenMode};
use crate::terminal::style::style_add;
use crate::terminal::tty_acs::tty_acs_reverse_get;
use crate::terminal::tty_draw::TtyDrawingScreen;
use crate::terminal::tty_driver::{
    RestorePlan, TtyOutputChunk, TtyOutputSender, TtyRestore, TtyTransport, apply_termios, set_nonblocking,
    tty_output_channel,
};
use crate::terminal::tty_keys::{KeyTrie, TtyKeys};
use crate::terminal::tty_term::{TermCapValue, TermCaps, TermFlags, tty_term_create};
use crate::terminal::utf8::Utf8Char;

#[path = "tty.rs"]
mod terminal;
pub use terminal::*;
pub(crate) use terminal::{TtyClient, TtyDriveOutcome, TtyDriver};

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
        client: ClientKey,
    }

    impl Fixture {
        pub(crate) fn new() -> Self {
            let core = crate::app::core::test_support::test_core();
            let handle = core.handle();
            let key = crate::app::server_client::test_support::register_test_client(&core, b"tty-deadline-test");

            let mut tty = Box::new(Tty::new());
            tty.set_client_identity(handle, key);
            let resource = ResourceId::new(1, 1).expect("test resource identity is nonzero");
            let source = ResourceEpoch::new(resource, IoEpoch::INITIAL);
            let progress = Rc::new(TransportProgress::default());
            tty.native_mut()
                .register(source, Rc::clone(&progress));
            core.with_registry_mut(|registry| {
                let terminal = registry
                    .client_mut(key)
                    .unwrap()
                    .tty_mut();
                terminal.set_client_identity(handle, key);
                terminal
                    .native_mut()
                    .register(source, progress);
            });
            Self {
                core,
                tty,
                client: key,
            }
        }

        pub(crate) fn core(&self) -> &CoreOwner {
            &self.core
        }

        pub(crate) fn client_key(&self) -> ClientKey {
            self.client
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
                        registry
                            .client_mut(self.client)
                            .unwrap()
                            .tty_mut(),
                    )
                })
        }

        pub(crate) fn tty_mut(&mut self) -> &mut Tty {
            &mut self.tty
        }

        pub(super) fn owner(&self) -> DeadlineOwner {
            self.tty
                .native()
                .deadline_owner()
                .expect("test TTY has no resource epoch")
        }
    }
}
