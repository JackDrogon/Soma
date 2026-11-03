use std::cell::{Ref, RefCell, RefMut};
use std::future::Future;
use std::io::{self, Read, Write};
use std::num::NonZeroU64;
use std::os::unix::net::UnixStream;
use std::pin::{Pin, pin};
use std::rc::Rc;
use std::task::{Context, Poll, Waker};
use std::time::Instant;

use bstr::BString;
use rustix::fs::{self, OFlags};
use soma_config::config_globals::ConfigGlobals;
use soma_emulator::option_choices::ExtendedKeys;
use soma_emulator::screen_resources::ScreenResources;
use soma_error::error::Result;
use soma_grid::hyperlinks::HyperlinkStore;
use soma_id::model_key::ClientKey;
use soma_id::root_id::RootId;
use soma_log::text_diagnostics::LoggedCharacterTable;
use soma_resource::handle::Handle;
use soma_resource::io::Io;
use soma_resource::kind::Tty as TtyResource;
use soma_resource::port::Port;
use soma_resource::stream::{BlockingMode, Stream};
use soma_slots::slot_map::SlotMap;
use soma_text::width::width_table::WidthTable;
use soma_timer::deadlines::DispatchOrders;
use soma_timer::timer_table::Timers;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use crate::client_terminal::ClientTerminal;
use crate::client_tty::tty::Tty;
use crate::keys::tty_keys::TtyKeys;
use crate::term::{TermCaps, TermDiscoveryInput, tty_term_create};
use crate::tty_state::TtyState;
use crate::tty_timer::{TtyTimerOwner, TtyTimers};

/// The client name the fixture reports to terminal discovery.
const CLIENT_NAME: &[u8] = b"tty-fixture";

/// Terminal-local state assembled from production constructors, without another crate's fixtures.
pub(crate) struct TtyFixture {
    globals: ConfigGlobals,
    orders: DispatchOrders,
    // The fixed turn time every terminal timer is armed from.
    now: Instant,
    screen: ScreenResources,
    stream: TerminalStream,
    _clients: SlotMap<ClientKey, ()>,
    state: TtyState,
    terminal: RefCell<Box<ClientTerminal>>,
    root: RootId,
    client: ClientKey,
}

impl TtyFixture {
    /// Fresh stores without option defaults, as an empty role root starts, and a TTY registered on one resource
    /// epoch so its deadlines have an owner.
    pub(crate) fn new() -> Self {
        let root = RootId::from_raw(NonZeroU64::MIN);
        let mut clients = SlotMap::default();
        let client = clients.insert(());
        let mut terminal = Box::new(ClientTerminal::new());
        let tty = terminal.tty_mut();
        tty.set_client_identity(root, client);
        let mut stream = TerminalStream::open();
        tty.native_mut()
            .register(stream.take_handle());
        Self {
            globals: ConfigGlobals::new(),
            orders: DispatchOrders::default(),
            now: Instant::now(),
            screen: {
                let widths = Rc::new(WidthTable::default());
                ScreenResources {
                    hyperlink_store: Rc::new(RefCell::new(HyperlinkStore::new(Rc::clone(&widths)))),
                    widths,
                    characters: Rc::new(LoggedCharacterTable::default()),
                    extended_keys: ExtendedKeys::Off,
                }
            },
            stream,
            _clients: clients,
            state: TtyState::new(),
            terminal: RefCell::new(terminal),
            root,
            client,
        }
    }

    /// Gives another TTY this fixture's client identity, as registering a client does for its terminal.
    pub(crate) fn identify(&self, tty: &mut Tty) -> ClientKey {
        tty.set_client_identity(self.root, self.client);
        self.client
    }

    /// Terminal options remain local to this fixture.
    pub(crate) fn globals(&self) -> &ConfigGlobals {
        &self.globals
    }

    /// Terminal timers shared by the fixture's decoder and terminal.
    pub(crate) fn deadlines(&self) -> TtyTimers<'_> {
        Timers::new(
            self.state
                .timers(),
            &self.orders,
            self.now,
        )
    }

    /// Shared width policy used by terminal decoding and screen grids.
    pub(crate) fn widths(&self) -> &Rc<WidthTable> {
        &self
            .screen
            .widths
    }

    /// Shared character identity table used by terminal decoding and screen grids.
    pub(crate) fn characters(&self) -> &Rc<LoggedCharacterTable> {
        &self
            .screen
            .characters
    }

    /// Shares the fixture's real screen resources when a drawing scene needs a standalone screen.
    pub(crate) fn screen_resources(&self) -> ScreenResources {
        self.screen
            .clone()
    }

    /// Hands the TTY's pending output to its stream and returns what reached the terminal.
    pub(crate) fn output_bytes(&self) -> Vec<u8> {
        self.with_tty(Tty::submit_output);
        self.stream
            .written()
    }

    /// The role's terminal state: registered terminal descriptions, the tty log and the shared tparm variables.
    pub(crate) fn state(&self) -> &TtyState {
        &self.state
    }

    /// Exclusively lends the client terminal for the callback; existing terminal or TTY guards must be dropped.
    fn with_terminal<R>(&self, use_terminal: impl FnOnce(&mut ClientTerminal) -> R) -> R {
        use_terminal(
            &mut self
                .terminal
                .borrow_mut(),
        )
    }

    /// Exclusively lends the fixture's TTY for the callback without exposing its containing terminal.
    pub(crate) fn with_tty<R>(&self, use_tty: impl FnOnce(&mut Tty) -> R) -> R {
        self.with_terminal(|terminal| use_tty(terminal.tty_mut()))
    }

    /// Reads the fixture's TTY; the guard must end before `with_tty`/`tty_mut` or any step that writes it.
    pub(crate) fn tty(&self) -> Ref<'_, Tty> {
        Ref::map(
            self.terminal
                .borrow(),
            |terminal| terminal.tty(),
        )
    }

    /// Writes the fixture's TTY; the guard must end before any other access to it.
    pub(crate) fn tty_mut(&self) -> RefMut<'_, Tty> {
        RefMut::map(
            self.terminal
                .borrow_mut(),
            |terminal| terminal.tty_mut(),
        )
    }

    /// The decoder inputs the server's terminal input assembles: deadlines, width and character tables.
    pub(crate) fn keys(&self) -> TtyKeys<'_> {
        TtyKeys::new(self.deadlines(), self.widths(), self.characters())
    }

    /// Returns the deadline identity of the fixture TTY's currently registered resource epoch.
    pub(crate) fn owner(&self) -> TtyTimerOwner {
        self.with_tty(|tty| {
            tty.native()
                .deadline_owner()
                .expect("fixture TTY has a resource epoch")
        })
    }

    /// Discovers capabilities with the same options and identity as the fixture terminal.
    pub(crate) fn create_term(&self, name: &[u8], capabilities: &[BString]) -> Result<Box<TermCaps>> {
        self.with_terminal(|terminal| {
            let options = self
                .globals
                .global_options()
                .borrow();
            let input = TermDiscoveryInput {
                client_name: CLIENT_NAME,
                name,
                capabilities,
                colorterm: None,
                configured_features: options.array_values(b"terminal-features"),
                overrides: options.array_values(b"terminal-overrides"),
            };
            tty_term_create(&self.state, terminal, input).term
        })
    }
}

impl Default for TtyFixture {
    fn default() -> Self {
        Self::new()
    }
}

/// A terminal stream over one end of a socket pair, written inline so tests need no runtime; the other end receives
/// what the stream writes.
pub(crate) struct TerminalStream {
    handle: Option<Handle<TtyResource>>,
    port: Port<TtyResource>,
    descriptor: UnixStream,
    peer: UnixStream,
}

impl TerminalStream {
    /// Opens the stream in a fresh resource table; its handle waits for [`TerminalStream::take_handle`].
    pub(crate) fn open() -> Self {
        let (local, peer) = UnixStream::pair().expect("open terminal fixture socket pair");
        peer.set_nonblocking(true)
            .expect("make terminal fixture peer nonblocking");
        let io = Rc::new(Io::default());
        let descriptor = local
            .try_clone()
            .expect("duplicate terminal fixture descriptor");
        let handle = io.open::<TtyResource>(Box::new(InlineTerminalStream {
            socket: local,
        }));
        let port = io.port(handle.reference());
        Self {
            handle: Some(handle),
            port,
            descriptor,
            peer,
        }
    }

    /// The stream's single owner, for the terminal under test.
    pub(crate) fn take_handle(&mut self) -> Handle<TtyResource> {
        self.handle
            .take()
            .expect("terminal fixture handle already taken")
    }

    /// The stream's operations.
    pub(crate) fn port(&self) -> Port<TtyResource> {
        self.port
            .clone()
    }

    /// Observes shared descriptor flags through the fixture's own duplicate.
    pub(crate) fn is_nonblocking(&self) -> bool {
        fs::fcntl_getfl(&self.descriptor)
            .expect("terminal fixture flags")
            .contains(OFlags::NONBLOCK)
    }

    /// Runs one round of the stream's read/write loop, which writes its queued output inline, then returns what
    /// reached the other end.
    pub(crate) fn written(&self) -> Vec<u8> {
        let mut io_loop = pin!(
            self.port()
                .io_loop()
        );
        let round = io_loop
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()));
        assert!(round.is_pending(), "the terminal fixture stream ended");
        let mut bytes = Vec::new();
        let mut peer = &self.peer;
        let mut chunk = [0; 4096];
        loop {
            match peer.read(&mut chunk) {
                Ok(0) => break,
                Ok(read) => bytes.extend_from_slice(&chunk[..read]),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) => panic!("terminal fixture peer read: {error}"),
            }
        }
        bytes
    }
}

/// Inline socket I/O with the terminal control needed by synchronous lifecycle tests.
struct InlineTerminalStream {
    socket: UnixStream,
}

impl AsyncRead for InlineTerminalStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let read = self
            .socket
            .read(buf.initialize_unfilled())?;
        buf.advance(read);

        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for InlineTerminalStream {
    fn poll_write(mut self: Pin<&mut Self>, _cx: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        Poll::Ready(
            self.socket
                .write(bytes),
        )
    }

    fn poll_flush(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(
            self.socket
                .flush(),
        )
    }

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

impl Stream for InlineTerminalStream {
    fn set_blocking_mode(&self, mode: BlockingMode) -> io::Result<()> {
        let is_nonblocking = mode == BlockingMode::Nonblocking;
        self.socket
            .set_nonblocking(is_nonblocking)
    }
}
