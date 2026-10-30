use crate::deadline::DeadlineOwner;
use crate::emulator::test_support::EmulatorFixture;
use crate::kernel::RootId;
use crate::kernel::error::Result;
use crate::kernel::model_key::ClientKey;
use crate::mux::MuxBorrow;
use crate::mux::test_support::MuxFixture;
use crate::runtime::flow::{ResourceFlowProducer, TransportProgress, data_entry};
use crate::runtime::{IoResources, UnregisteredResource};
use crate::tty::client_terminal::ClientTerminal;
use crate::tty::driver::{tty_event_channel, tty_output_channel};
use crate::tty::keys::TtyKeys;
use crate::tty::term::{TermCaps, TermDiscoveryInput, tty_term_create};
use crate::tty::tty_state::TtyState;
use crate::tty::{Tty, TtyTransport};
use bstr::BString;
use std::cell::{Ref, RefCell, RefMut};
use std::io::Read;
use std::num::NonZeroU64;
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::time::Duration;

/// The client name the fixture reports to terminal discovery.
pub const CLIENT_NAME: &[u8] = b"tty-fixture";

/// The tty layer's own fixture: the mux fixture's stores plus the role's `TtyState` and one client's terminal
/// state (`ClientTerminal`, which owns the `Tty`) whose identity and transport registration the fixture mints.
/// Terminal descriptions come from tty discovery against that terminal, so discovered features accumulate as
/// they do on a client; the client record itself (name, environment, flags), output sampling and redraw requests
/// belong to the client layer and do not exist here.
pub struct TtyFixture {
    mux: MuxFixture,
    state: TtyState,
    terminal: RefCell<Box<ClientTerminal>>,
    root: RootId,
    client: ClientKey,
}

impl TtyFixture {
    /// Fresh stores without option defaults, as an empty role root starts, and a TTY registered on one resource
    /// epoch so its deadlines have an owner.
    pub fn new() -> Self {
        let root = RootId::from_raw(NonZeroU64::MIN);
        let client = ClientKey::from_parts(1, 1).expect("slot one is a valid key");
        let mut terminal = Box::new(ClientTerminal::new());
        let tty = terminal.tty_mut();
        tty.set_client_identity(root, client);
        let resource = crate::runtime::test_support::resource(1);
        let source =
            crate::runtime::test_support::resource_epoch(resource, crate::runtime::test_support::INITIAL_EPOCH);
        tty.native_mut()
            .register(source, Rc::new(TransportProgress::default()));
        Self {
            mux: MuxFixture::bare(),
            state: TtyState::new(),
            terminal: RefCell::new(terminal),
            root,
            client,
        }
    }

    /// Gives another TTY this fixture's client identity, as registering a client does for its terminal.
    pub fn identify(&self, tty: &mut Tty) -> ClientKey {
        tty.set_client_identity(self.root, self.client);
        self.client
    }

    pub fn mux(&self) -> MuxBorrow<'_> {
        self.mux
            .mux()
    }

    /// The emulator stores below the mux: character and width tables, screen resources, deadlines.
    pub fn emulator(&self) -> &EmulatorFixture {
        self.mux
            .emulator()
    }

    /// The role's terminal state: registered terminal descriptions, the tty log and the shared tparm variables.
    pub fn state(&self) -> &TtyState {
        &self.state
    }

    pub fn with_terminal<R>(&self, use_terminal: impl FnOnce(&mut ClientTerminal) -> R) -> R {
        use_terminal(
            &mut self
                .terminal
                .borrow_mut(),
        )
    }

    pub fn with_tty<R>(&self, use_tty: impl FnOnce(&mut Tty) -> R) -> R {
        self.with_terminal(|terminal| use_tty(terminal.tty_mut()))
    }

    /// Reads the fixture's TTY; the guard must end before `with_tty`/`tty_mut` or any step that writes it.
    pub fn tty(&self) -> Ref<'_, Tty> {
        Ref::map(
            self.terminal
                .borrow(),
            |terminal| terminal.tty(),
        )
    }

    /// Writes the fixture's TTY; the guard must end before any other access to it.
    pub fn tty_mut(&self) -> RefMut<'_, Tty> {
        RefMut::map(
            self.terminal
                .borrow_mut(),
            |terminal| terminal.tty_mut(),
        )
    }

    /// The decoder inputs the server's terminal input assembles: deadlines, width and character tables.
    pub fn keys(&self) -> TtyKeys<'_> {
        let emulator = self.emulator();
        TtyKeys::new(emulator.deadlines(), emulator.widths(), emulator.characters())
    }

    pub fn owner(&self) -> DeadlineOwner {
        self.with_tty(|tty| {
            tty.native()
                .deadline_owner()
                .expect("fixture TTY has a resource epoch")
        })
    }

    /// Discovers a terminal description against the fixture's terminal with [`discover_term`].
    pub fn create_term(&self, name: &[u8], capabilities: &[BString]) -> Result<Box<TermCaps>> {
        self.with_terminal(|terminal| {
            discover_term(&self.state, self.mux(), terminal, CLIENT_NAME, name, capabilities)
        })
    }
}

/// Discovers a terminal description against `terminal` the way identify does, reading `terminal-features` and
/// `terminal-overrides` from `mux`'s global options. The discovered features stay on that terminal; the client has
/// no `COLORTERM`, and the UTF-8 flag discovery may request is the client's and is dropped here.
pub fn discover_term(
    state: &TtyState,
    mux: MuxBorrow<'_>,
    terminal: &mut ClientTerminal,
    client_name: &[u8],
    name: &[u8],
    capabilities: &[BString],
) -> Result<Box<TermCaps>> {
    let globals = mux.globals();
    let (configured_features, overrides) = {
        let options = globals
            .global_options()
            .borrow();
        (options.array_items(b"terminal-features"), options.array_items(b"terminal-overrides"))
    };
    let input = TermDiscoveryInput {
        client_name,
        name,
        capabilities,
        colorterm: None,
        configured_features,
        overrides,
    };
    tty_term_create(state, terminal, input).term
}

/// Named forwarders to the terminal owner's private fields and module-private cursor/attribute/output steps.
pub mod tty {
    pub use crate::tty::client_tty::test_hooks::{
        UNKNOWN_ROW, clear_output, current_attributes, cursor_column, cursor_row, deadline_orders, input,
        input_mut, invalidate_attributes, last_column, last_mouse, last_requests, last_row, new, queue_output,
        region_upper, set_cursor_row, set_cursor_x, set_pending_requests, set_region, set_width,
    };
}

/// Named forwarders to the native transport state's crate-private queries.
pub mod tty_native {
    pub use crate::tty::client_tty::test_hooks::{connect_output, key_expired, lifecycle};
}

/// Named forwarders to a terminal description's crate-private construction, expansion and override steps.
pub mod term_caps {
    pub use crate::tty::term::test_hooks::{
        apply_configured_overrides, expand_capability, string_i, string_ss, unregistered,
    };
}

/// Named forwarders to a client terminal's crate-private feature steps.
pub mod client_terminal {
    pub use crate::tty::client_terminal::test_hooks::{add_terminal_features, apply_default_features};
}

/// Named forwarders to the role's terminal state's crate-private debug log access.
pub mod tty_state {
    pub use crate::tty::tty_state::test_hooks::{set_tty_log, tty_log};
}

/// Named forwarder to decoded terminal input's crate-private constructor.
pub mod terminal_key_input {
    pub use crate::tty::terminal_key_input::test_hooks::new;
}

/// The terminfo parameter types a terminal's capabilities expand with, for upper tests whose crate does not depend
/// on terminfo itself.
pub mod tparm {
    pub use crate::terminfo::tparm::{Param, Variables};
}

/// Flushes queued bytes through the production transport to an owned socket and returns them. `with_tty` lends
/// the TTY, inside the caller's own borrow, to a step that connects the output channel and submits the queue;
/// the transport then runs outside that borrow.
pub fn flush_output(with_tty: impl FnOnce(&mut dyn FnMut(&mut Tty) -> usize) -> usize) -> Vec<u8> {
    let runtime = crate::runtime::build_current_thread().expect("TTY output runtime");
    runtime.block_on(async {
        // Step 1: an owned socket pair registered as the transport resource.
        let (stream, mut reader) = UnixStream::pair().expect("TTY output socket");
        stream
            .set_nonblocking(true)
            .expect("nonblocking TTY output");
        reader
            .set_nonblocking(true)
            .expect("nonblocking TTY reader");
        let mut resources = IoResources::default();
        let resource = resources
            .try_register(UnregisteredResource::fd(stream.into()))
            .expect("register TTY output socket");
        let source = resources
            .source(resource)
            .expect("TTY output epoch");
        let progress = resources
            .transport_progress(resource)
            .expect("TTY output progress");

        // Step 2: the caller's borrow connects the TTY to the channel and submits what it has queued.
        let (sender, receiver) = tty_output_channel();
        let mut sender = Some(sender);
        let length = with_tty(&mut |tty: &mut Tty| {
            let length = tty.output_len();
            let sender = sender
                .take()
                .expect("the output channel connects once");
            tty.native_mut()
                .connect_output(sender, Rc::clone(&progress));
            tty.submit_output();
            length
        });
        if length == 0 {
            return Vec::new();
        }

        // Step 3: run the production transport until every queued byte has reached the reader.
        let lease = resources
            .try_lease_pollable(resource)
            .expect("lease TTY output socket");
        let (events, _receiver) = tty_event_channel();
        let (cancel, cancelled) = tokio::sync::watch::channel(false);
        let (data, _data_receiver) = data_entry();
        let transport = TtyTransport::new(
            source,
            lease,
            receiver,
            events,
            cancelled,
            progress,
            ResourceFlowProducer::new(source, data),
        )
        .run();
        tokio::pin!(transport);
        let read = async {
            let mut bytes = Vec::with_capacity(length);
            let mut buffer = [0; 4096];
            while bytes.len() < length {
                match reader.read(&mut buffer) {
                    Ok(0) => panic!("TTY output socket closed before all bytes arrived"),
                    Ok(count) => bytes.extend_from_slice(&buffer[..count]),
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        tokio::task::yield_now().await;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(error) => panic!("TTY output read: {error}"),
                }
            }
            bytes
        };
        tokio::time::timeout(Duration::from_secs(2), async {
            tokio::select! {
                _ = &mut transport => panic!("TTY output transport exited before all bytes arrived"),
                bytes = read => {
                    cancel.send(true).expect("stop TTY output transport");
                    transport.await;
                    bytes
                }
            }
        })
        .await
        .expect("TTY output deadline")
    })
}
