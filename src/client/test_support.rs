use super::client_state::ClientState;
use super::file::client_file_owners::ClientFileOwners;
use super::{Client, ClientBorrow, ClientBorrowInit, FileEventReceiver, FileEventSender, file_event_channel};
use crate::config::ConfigState;
use crate::config::key_bindings::KeyBindings;
use crate::config::options::{OptionScope, OptionStore};
use crate::emulator::test_support::EmulatorFixture;
use crate::kernel::RootId;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::Result;
use crate::kernel::model_key::{ClientKey, SessionKey};
use crate::mux::MuxBorrow;
use crate::mux::session::SessionInit;
use crate::mux::test_support::MuxFixture;
use crate::platform::account::HomeDirectory;
use crate::process::ProcessIo;
use crate::process::test_support::ProcessIoState;
use crate::queue::QueueStore;
use crate::runtime::flow::TransportProgress;
use crate::runtime::{IoContext, TurnClock};
use crate::tmux_transport::{PeerId, PeerWrite, Peers};
use crate::tty::Tty;
use crate::tty::term::TermCaps;
use crate::tty::test_support::discover_term;
use crate::tty::tty_state::TtyState;
use bstr::BString;
use std::future::poll_fn;
use std::io;
use std::num::NonZeroU64;
use std::os::fd::OwnedFd;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// The client layer's own fixture: the mux fixture's stores plus every store the client bundle lends (client records,
/// file owners, command queue, key bindings, config state, the role's tty state, turn clock, home directory) under one
/// root identity, and an outbound I/O half. Clients may be records only or connected to an outbound-only peer; ui
/// views, sessions created through the server use case and inbound identify dispatch belong to upper layers and do
/// not exist here.
pub struct ClientFixture {
    stores: ClientStores,
    io: ClientIoFixture,
}

/// The fixture's outbound half, held next to the stores as the role driver is held next to the root: the peer table,
/// the process I/O backing and the file-event route. [`ClientFixture::split`] lends it beside the client bundle.
pub struct ClientIoFixture {
    // Release peer socket holds before the resource table drops, as in the role driver.
    peers: Peers,
    io_state: ProcessIoState,
    file_events: FileEventSender,
    _file_receiver: FileEventReceiver,
}

/// The process/runtime I/O and file-event views used by the client's wire tests, without server facilities.
pub struct FixtureIo<'a> {
    process_io: ProcessIo<'a>,
    file_events: &'a FileEventSender,
}

impl<'a> FixtureIo<'a> {
    fn new(state: &'a mut ProcessIoState, file_events: &'a FileEventSender) -> Self {
        Self {
            process_io: state.io(),
            file_events,
        }
    }

    /// Borrows process facilities for a narrower operation.
    pub fn process_io(&mut self) -> &mut ProcessIo<'a> {
        &mut self.process_io
    }

    /// Borrows runtime facilities for an operation with no process requirements.
    pub fn io(&mut self) -> &mut IoContext<'a> {
        self.process_io
            .io()
    }

    /// Borrows the file-event route independently of the mutable runtime block.
    pub fn file_events(&self) -> &'a FileEventSender {
        self.file_events
    }
}

/// Store borrowing is independent of mutable transport state, so connecting never borrows the whole fixture.
struct ClientStores {
    mux: MuxFixture,
    tty: TtyState,
    clients: ClientState,
    files: ClientFileOwners,
    queue: QueueStore,
    bindings: KeyBindings,
    config: ConfigState,
    clock: TurnClock,
    home: HomeDirectory,
    root: RootId,
}

impl ClientStores {
    fn new() -> Self {
        Self {
            mux: MuxFixture::bare(),
            tty: TtyState::new(),
            clients: ClientState::new(),
            files: ClientFileOwners::new(),
            queue: QueueStore::new(),
            bindings: KeyBindings::new(),
            config: ConfigState::new(),
            clock: TurnClock::default(),
            home: HomeDirectory::default(),
            root: RootId::from_raw(NonZeroU64::MIN),
        }
    }

    fn borrow(&self) -> ClientBorrow<'_> {
        ClientBorrow::new(ClientBorrowInit {
            mux: self
                .mux
                .mux(),
            clients: &self.clients,
            files: &self.files,
            queue: &self.queue,
            bindings: &self.bindings,
            characters: self
                .mux
                .emulator()
                .characters(),
            config: &self.config,
            tty: &self.tty,
            clock: &self.clock,
            home: &self.home,
            root: self.root,
        })
    }
}

impl ClientFixture {
    /// Fresh stores without option defaults, as an empty role root starts. No tasks are spawned.
    pub fn new() -> Self {
        Self {
            stores: ClientStores::new(),
            io: ClientIoFixture::new(),
        }
    }

    /// The client bundle over this fixture's stores, assembled as the role root assembles it.
    pub fn borrow(&self) -> ClientBorrow<'_> {
        self.stores
            .borrow()
    }

    /// The client bundle and the outbound I/O half at once, as a wire test holds the root and the role driver.
    pub fn split(&mut self) -> (ClientBorrow<'_>, &mut ClientIoFixture) {
        (
            self.stores
                .borrow(),
            &mut self.io,
        )
    }

    /// Discovers a terminal description against a registered client's terminal with
    /// [`crate::tty::test_support::discover_term`], reporting the client's name as the server's `create_term` does.
    pub fn create_term(&self, key: ClientKey, name: &[u8], capabilities: &[BString]) -> Result<Box<TermCaps>> {
        let clients = self.borrow();
        clients.with_clients_mut(|records| {
            let client = records
                .client_mut(key)
                .expect("fixture client is registered");
            let client_name = BString::from(client.name());
            discover_term(clients.tty(), clients.mux(), client.terminal_mut(), &client_name, name, capabilities)
        })
    }

    pub fn mux(&self) -> MuxBorrow<'_> {
        self.stores
            .mux
            .mux()
    }

    /// The mux fixture below, for its model-building steps (windows, links, panes).
    pub fn mux_fixture(&self) -> &MuxFixture {
        &self
            .stores
            .mux
    }

    /// The emulator stores below the mux: character and width tables, screen resources, deadlines.
    pub fn emulator(&self) -> &EmulatorFixture {
        self.stores
            .mux
            .emulator()
    }

    /// Inserts a named client with no flags and no session.
    pub fn client(&self, name: &[u8]) -> ClientKey {
        insert_client(self.borrow(), name, ClientFlags::empty(), None)
    }

    /// Inserts a named client with `flags`, attached to `session` without attachment side effects.
    pub fn client_with(&self, name: &[u8], flags: ClientFlags, session: Option<SessionKey>) -> ClientKey {
        insert_client(self.borrow(), name, flags, session)
    }

    /// Inserts a named client whose terminal is registered on one transport resource epoch, so its terminal
    /// deadlines have an owner and its queued output can be flushed with [`Self::bytes`].
    pub fn terminal_client(&self, name: &[u8]) -> ClientKey {
        let key = self.client(name);
        self.register_terminal(key);
        key
    }

    /// Registers an inserted client's terminal on one transport resource epoch, as [`Self::terminal_client`] does.
    pub fn register_terminal(&self, key: ClientKey) {
        let resource = crate::runtime::test_support::resource(1);
        let source =
            crate::runtime::test_support::resource_epoch(resource, crate::runtime::test_support::INITIAL_EPOCH);
        self.with_tty(key, |tty| {
            tty.native_mut()
                .register(source, Rc::new(TransportProgress::default()));
        });
    }

    /// A named session with status and locking off and no creation pin, as the root `session` fixture leaves it;
    /// built with the mux data steps, so the ui status cache the server use case fills is absent.
    pub fn session(&self, name: &[u8]) -> SessionKey {
        let key = self
            .stores
            .mux
            .session(quiet_session_init(name));
        self.mux()
            .with_registry_mut(|registry| crate::mux::test_support::model_registry::unpin_session(registry, key))
            .unwrap();
        key
    }

    /// Lends a client's terminal.
    pub fn with_tty<R>(&self, key: ClientKey, use_tty: impl FnOnce(&mut Tty) -> R) -> R {
        self.borrow()
            .with_clients_mut(|clients| {
                use_tty(
                    clients
                        .client_mut(key)
                        .expect("fixture client is registered")
                        .tty_mut(),
                )
            })
    }

    /// Flushes a client's queued terminal bytes through the production transport, outside the registry borrow.
    pub fn bytes(&self, key: ClientKey) -> Vec<u8> {
        crate::tty::test_support::flush_output(|submit| self.with_tty(key, |tty| submit(tty)))
    }
}

impl ClientIoFixture {
    /// A fresh outbound half for a layer above that pairs it with its own stores, as the role driver pairs with the
    /// root.
    pub fn new() -> Self {
        let io_state = ProcessIoState::new();
        let (file_events, file_receiver) = file_event_channel();
        Self {
            peers: Peers::new(Arc::clone(io_state.endpoint_ready())),
            io_state,
            file_events,
            _file_receiver: file_receiver,
        }
    }

    /// Borrows the same runtime and file-event views that wire tests use on the role driver.
    pub fn io_context(&mut self) -> FixtureIo<'_> {
        FixtureIo::new(&mut self.io_state, &self.file_events)
    }

    /// Borrows I/O views alongside the peer table for operations that need both owners.
    pub fn io_context_and_peers(&mut self) -> (FixtureIo<'_>, &mut Peers) {
        (FixtureIo::new(&mut self.io_state, &self.file_events), &mut self.peers)
    }

    /// The process I/O block, the file-event route and the peer table at once, for a layer above that assembles its
    /// own I/O view around them.
    pub fn parts(&mut self) -> (ProcessIo<'_>, &FileEventSender, &mut Peers) {
        (
            self.io_state
                .io(),
            &self.file_events,
            &mut self.peers,
        )
    }

    /// Creates the production client and its peer, without the server's ui companion. Requires an entered runtime.
    pub fn connect(&mut self, clients: ClientBorrow<'_>, fd: OwnedFd) -> ClientKey {
        let mut io = FixtureIo::new(&mut self.io_state, &self.file_events);
        super::lifecycle::create_client_from_fd(clients, fd, &mut self.peers, io.process_io())
    }

    /// Writes only this peer's accepted output, with a two-second total deadline. Missing/terminal peers fail.
    /// Readiness is only a wakeup: no inbound dispatch, file completion delivery, task or process-exit shortcut runs.
    pub async fn flush_outbound(&mut self, id: PeerId) -> io::Result<()> {
        let ready = self
            .io_state
            .endpoint_ready();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        loop {
            self.peers
                .drain_outbox();
            let peer = self
                .peers
                .peer(id)
                .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "fixture peer is missing"))?;
            if peer.is_terminal() {
                return Err(io::Error::new(io::ErrorKind::BrokenPipe, "fixture peer is terminal"));
            }
            if !peer.has_pending_output() {
                return Ok(());
            }

            // Consume wakeups before service so a partial write can rearm. Each flush also tries its target
            // directly: another peer's consumed wakeup must not strand that peer's later outbound flush.
            for _ in 0..ready.len() {
                let _ = ready.pop();
            }
            if matches!(
                self.peers
                    .write_peer(id)?,
                PeerWrite::End
            ) {
                return Err(io::Error::new(io::ErrorKind::BrokenPipe, "fixture peer ended"));
            }
            if !self
                .peers
                .peer(id)
                .unwrap()
                .has_pending_output()
            {
                return Ok(());
            }
            tokio::time::timeout_at(deadline, poll_fn(|context| ready.poll_ready(context)))
                .await
                .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "fixture outbound flush timed out"))?;
        }
    }
}

/// Named forwarders to the client aggregate's private fields and crate-private steps.
pub mod client {
    pub use crate::client::test_hooks::{
        acknowledge_redraw, empty, flags_mut, identify_name, input_last_activity_time,
        input_set_click_deadline_order, input_set_repeat_deadline_order, mark_dead, pause_age_mut, peer_sender,
        session_mut, set_fd, set_peer, set_registry_identity, set_theme, set_theme_colour, set_theme_colours,
        take_peer, teardown_started, term_features, theme_colours, touch_activity,
    };
}

/// Named forwarders to the identified descriptors' crate-private slot steps.
pub mod identified_descriptors {
    pub use crate::client::test_hooks::{has_stdout, replace_stdin, replace_stdout};
}

/// Named forwarders to the client registry's crate-private storage steps.
pub mod client_registry {
    pub use crate::client::test_hooks::{insert_client, pin_client, unpin_client};
}

/// Named forwarders to the file view's module-private file creation.
pub mod client_files {
    pub use crate::client::file::test_hooks::{create_with_client, create_without_peer};
}

/// Named forwarders to the file owners' exclusive registry borrow, stream allocation and the module-private file and
/// I/O setup.
pub mod client_file_owners {
    pub use crate::client::file::client_file_owners::test_hooks::{
        allocate_file_stream, insert_file, install_pollable_write, with_registry_mut,
    };
}

/// Named forwarder to the file registry's crate-private removal.
pub mod client_file_registry {
    pub use crate::client::file::test_hooks::remove_client_file;
}

/// The terminal names a client's tests step through, for layers above that read client terminals but do not depend
/// on tty: the flag and feature types and the terminal fixtures a client's `Tty` is set up with.
pub mod tty {
    pub use crate::tty::TtyFlags;
    pub use crate::tty::features::{TerminalFeatures, tty_parse_features};
    pub use crate::tty::term::TermFlags;
    pub use crate::tty::test_support::{client_terminal, term_caps};
}

/// A named session's creation inputs with the status line and locking off, the fixtures' session shape.
pub fn quiet_session_init(name: &[u8]) -> SessionInit<'_> {
    let mut options = Box::new(OptionStore::new(Some(OptionScope::SESSION)));
    options.set_number(b"status", 0);
    options.set_number(b"lock-after-time", 0);
    SessionInit {
        prefix: None,
        name: Some(name),
        cwd: None,
        environment: Box::default(),
        options,
        termios: None,
    }
}

/// Inserts a named client record with `flags`, attached to `session` without attachment side effects, and binds its
/// terminal to the record's stable identity; registering the client's ui view is the caller's step.
pub fn insert_client(
    clients: ClientBorrow<'_>,
    name: &[u8],
    flags: ClientFlags,
    session: Option<SessionKey>,
) -> ClientKey {
    let mut owner = Client::empty();
    owner.identify_name(Some(BString::from(name)));
    owner.apply_flags(flags, ClientFlags::empty());
    let key = clients.with_registry_and_clients_mut(|models, clients| {
        owner.set_session(session.map(|key| {
            models
                .session(key)
                .expect("fixture session is registered")
        }));
        clients.insert_client(owner)
    });
    clients.with_clients_mut(|registry| {
        registry
            .client_mut(key)
            .unwrap()
            .set_registry_identity(clients.root(), key);
    });
    key
}
