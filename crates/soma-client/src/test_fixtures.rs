use std::cell::RefCell;
use std::fs::File;
use std::future::poll_fn;
use std::io::{self, Read};
use std::mem::MaybeUninit;
use std::num::NonZeroU64;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use bstr::BString;
use rustix::net::{SendAncillaryBuffer, SendAncillaryMessage, SendFlags, sendmsg};
use soma_cell::cell::GRID_DEFAULT_CELL;
use soma_cell::geometry::{Point, Size};
use soma_cell::style::Style;
use soma_config::config_globals::ConfigGlobals;
use soma_config::config_state::ConfigState;
use soma_config::key_bindings::key_bindings::KeyBindings;
use soma_config::options::option_owner::OptionOwner;
use soma_config::options::option_store::OptionStore;
use soma_config::options::schema::OptionScope;
use soma_config::options::table::OPTIONS_TABLE;
use soma_emulator::drawing_context::DrawingContext;
use soma_emulator::emulator_state::EmulatorState;
use soma_emulator::option_choices::ExtendedKeys;
use soma_emulator::pane_facts::PaneFacts;
use soma_emulator::pane_screen_store::PaneScreenStore;
use soma_emulator::screen::screen::Screen;
use soma_emulator::screen_output::{DrawingRanges, Redraw, ScreenOutput, ScreenOutputCommand};
use soma_emulator::screen_resources::ScreenResources;
use soma_emulator::screen_write::screen_writer::ScreenWriter;
use soma_emulator::screen_write::writer_screen::WriterScreen;
use soma_emulator::writer_borrow::WriterBorrow;
use soma_emulator::writer_dispatch_state::WriterDispatchState;
use soma_grid::history_clock::HistoryClock;
use soma_grid::hyperlinks::HyperlinkStore;
use soma_id::model_key::{ClientKey, PaneKey, SessionKey, WinLinkKey, WindowKey};
use soma_id::root_id::RootId;
use soma_job::job_io::JobIo;
use soma_job::job_registry::JobRegistry;
use soma_job::job_transport::{JobEventReceiver, JobEventSender, job_event_channel};
use soma_log::text_diagnostics::LoggedCharacterTable;
use soma_mux::deferred_free::{DeferredFree, DeferredFreeQueue};
use soma_mux::emulator_settings::default_emulator_settings;
use soma_mux::mux_borrow::{MuxBorrow, MuxBorrowInit};
use soma_mux::mux_state::MuxState;
use soma_mux::options::option_view::OptionView;
use soma_mux::options::option_views::OptionViews;
use soma_mux::session::sessions::{SessionInit, Sessions};
use soma_mux::window::panes::Panes;
use soma_mux::window::windows::Windows;
use soma_pane_io::pane_streams::PaneStreamState;
use soma_pane_process::pane_processes::PaneProcessState;
use soma_platform::account::HomeDirectory;
use soma_queue::queue_store::QueueStore;
use soma_resource::io::Io;
use soma_runtime::flow::core_flow_state::IoTaskExit;
use soma_runtime::flow::data_entry_receiver::{DataEntryReceiver, data_entry};
use soma_runtime::flow::data_entry_sender::DataEntrySender;
use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
use soma_runtime::flow::transport_progress::TransportProgress;
use soma_runtime::io_context::IoContext;
use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
use soma_runtime::witness::descriptor::Descriptor;
use soma_test_harness::local_runtime;
use soma_text::width::width_table::WidthTable;
use soma_timer::deadlines::DispatchOrders;
use soma_timer::turn_time::TurnTime;
use soma_tmux_ipc::frame::FrameHeader;
use soma_tmux_transport::peer_link::PeerRead;
use soma_tmux_transport::peer_message::PeerMessage;
use soma_tmux_transport::peer_sender::PeerSender;
use soma_tmux_transport::peers::{PeerId, PeerWrite, Peers};
use soma_tty::client_terminal::ClientTerminal;
use soma_tty::client_tty::tty::Tty;
use soma_tty::client_tty::tty_driver::{TtyDriver, TtyTransport};
use soma_tty::driver::tty_transport::{tty_event_channel, tty_output_channel};
use soma_tty::term::{TermCaps, TermDiscoveryInput, tty_term_create};
use soma_tty::tty_state::TtyState;
use soma_turn::deferred_frees::DeferredFrees;
use soma_turn::pending_work::PendingWork;
use soma_turn::turn_clock::TurnClock;
use tokio::runtime::Handle;
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::{task, time};

use super::client::Client;
use super::client_borrow::{ClientBorrow, ClientBorrowInit};
use super::client_state::ClientState;
use super::file::client_file_owners::ClientFileOwners;
use super::file::file_transport::{FileEventReceiver, FileEventSender, file_event_channel};
use crate::client_flags::ClientFlags;

/// The client layer's own fixture: production model stores plus every store the client bundle lends (client records,
/// file owners, command queue, key bindings, config state, the role's tty state, turn clock, home directory) under one
/// root identity, and an outbound I/O half. Clients may be records only or connected to an outbound-only peer; ui
/// views, sessions created through the server use case and inbound identify dispatch belong to upper layers and do
/// not exist here.
pub(crate) struct ClientFixture {
    stores: ClientStores,
    io: ClientIoFixture,
}

/// The fixture's outbound half, held next to the stores as the role driver is held next to the root: the peer table,
/// the process I/O backing and the file-event route. [`ClientFixture::split`] lends it beside the client bundle.
pub(crate) struct ClientIoFixture {
    // Release peer socket holds before the resource table drops, as in the role driver.
    peers: Peers,
    io_state: ProcessIoState,
    file_events: FileEventSender,
    _file_receiver: FileEventReceiver,
}

/// The process/runtime I/O and file-event views used by the client's wire tests, without server facilities.
pub(crate) struct FixtureIo<'a> {
    process_io: JobIo<'a>,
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
    pub(crate) fn process_io(&mut self) -> &mut JobIo<'a> {
        &mut self.process_io
    }

    /// Borrows runtime facilities for an operation with no process requirements.
    pub(crate) fn io(&mut self) -> &mut IoContext<'a> {
        self.process_io
            .io()
    }

    /// Borrows the file-event route independently of the mutable runtime block.
    pub(crate) fn file_events(&self) -> &'a FileEventSender {
        self.file_events
    }
}

/// Store borrowing is independent of mutable transport state, so connecting never borrows the whole fixture.
struct ClientStores {
    mux: MuxState,
    process: PaneProcessState,
    streams: PaneStreamState,
    ranks: DispatchOrders,
    globals: ConfigGlobals,
    screens: PaneScreenStore,
    screen_resources: ScreenResources,
    deferred_frees: DeferredFrees<DeferredFree>,
    pending_work: PendingWork,
    resources: RefCell<IoResources>,
    tty: TtyState,
    clients: ClientState,
    files: ClientFileOwners,
    queue: QueueStore,
    bindings: KeyBindings,
    config: ConfigState,
    clock: TurnClock,
    turn_time: TurnTime,
    home: HomeDirectory,
    root: RootId,
}

impl DeferredFreeQueue for ClientStores {
    fn defer_free(&self, deferred: DeferredFree) {
        self.deferred_frees
            .push(deferred, &self.pending_work);
    }
}

impl ClientStores {
    fn new() -> Self {
        let widths = Rc::new(WidthTable::default());
        Self {
            mux: MuxState::new(),
            process: PaneProcessState::new(),
            streams: PaneStreamState::new(Rc::new(Io::default())),
            ranks: DispatchOrders::default(),
            globals: ConfigGlobals::new(),
            screens: PaneScreenStore::default(),
            screen_resources: ScreenResources {
                hyperlink_store: Rc::new(RefCell::new(HyperlinkStore::new(Rc::clone(&widths)))),
                widths,
                characters: Rc::new(LoggedCharacterTable::default()),
                extended_keys: ExtendedKeys::Off,
            },
            deferred_frees: DeferredFrees::default(),
            pending_work: PendingWork::default(),
            resources: RefCell::new(IoResources::default()),
            tty: TtyState::new(),
            clients: ClientState::new(),
            files: ClientFileOwners::new(),
            queue: QueueStore::new(),
            bindings: KeyBindings::new(),
            config: ConfigState::new(),
            clock: TurnClock::default(),
            turn_time: TurnTime::new(Instant::now()),
            home: HomeDirectory::default(),
            root: RootId::from_raw(NonZeroU64::MIN),
        }
    }

    fn borrow(&self) -> ClientBorrow<'_> {
        ClientBorrow::new(ClientBorrowInit {
            mux: self.mux(),
            clients: &self.clients,
            files: &self.files,
            queue: &self.queue,
            bindings: &self.bindings,
            characters: &self
                .screen_resources
                .characters,
            config: &self.config,
            tty: &self.tty,
            pending_work: &self.pending_work,
            clock: &self.clock,
            home: &self.home,
            root: self.root,
        })
    }

    fn mux(&self) -> MuxBorrow<'_> {
        MuxBorrow::new(MuxBorrowInit {
            mux: &self.mux,
            process: &self.process,
            streams: &self.streams,
            ranks: &self.ranks,
            turn_time: &self.turn_time,
            globals: &self.globals,
            screens: &self.screens,
            widths: &self
                .screen_resources
                .widths,
            deferred_frees: self,
        })
    }
}

impl ClientFixture {
    /// Fresh stores without option defaults, as an empty role root starts. No tasks are spawned.
    pub(crate) fn new() -> Self {
        Self {
            stores: ClientStores::new(),
            io: ClientIoFixture::new(),
        }
    }

    /// The client bundle over this fixture's stores, assembled as the role root assembles it.
    pub(crate) fn borrow(&self) -> ClientBorrow<'_> {
        self.stores
            .borrow()
    }

    /// The client bundle and the outbound I/O half at once, as a wire test holds the root and the role driver.
    pub(crate) fn split(&mut self) -> (ClientBorrow<'_>, &mut ClientIoFixture) {
        (
            self.stores
                .borrow(),
            &mut self.io,
        )
    }

    /// Borrows the fixture's model, process and screen stores without adding server services.
    pub(crate) fn mux(&self) -> MuxBorrow<'_> {
        self.stores
            .mux()
    }

    /// The reclamation queue the driver would drain at its next safe point.
    pub(crate) fn deferred_frees(&self) -> &DeferredFrees<DeferredFree> {
        &self
            .stores
            .deferred_frees
    }

    /// The role's wakeup and shutdown state.
    pub(crate) fn pending_work(&self) -> &PendingWork {
        &self
            .stores
            .pending_work
    }

    /// Reads inherited options from this fixture's own model and global stores.
    pub(crate) fn options(&self, owner: OptionOwner) -> OptionView<'_> {
        OptionViews::new(
            &self
                .stores
                .mux,
            &self
                .stores
                .globals,
        )
        .at(owner)
    }

    /// Shared screen resources, constructed without another crate's fixture.
    pub(crate) fn screen_resources(&self) -> ScreenResources {
        self.stores
            .screen_resources
            .clone()
    }

    /// Inserts a named client with no flags and no session.
    pub(crate) fn client(&self, name: &[u8]) -> ClientKey {
        insert_client(self.borrow(), name, ClientFlags::empty(), None)
    }

    /// Inserts a named client with `flags`, attached to `session` without attachment side effects.
    pub(crate) fn client_with(&self, name: &[u8], flags: ClientFlags, session: Option<SessionKey>) -> ClientKey {
        insert_client(self.borrow(), name, flags, session)
    }

    /// Inserts a named client whose terminal is registered on one transport resource epoch, so its terminal
    /// deadlines have an owner and its queued output can be flushed with [`Self::bytes`].
    pub(crate) fn terminal_client(&self, name: &[u8]) -> ClientKey {
        let key = self.client(name);
        self.register_terminal(key);
        key
    }

    /// Registers an inserted client's terminal on one transport resource epoch, as [`Self::terminal_client`] does.
    pub(crate) fn register_terminal(&self, key: ClientKey) {
        let mut resources = self
            .stores
            .resources
            .borrow_mut();
        let descriptor = File::open("/dev/null").unwrap();
        let resource = resources
            .try_register(UnregisteredResource::fd(descriptor.into()))
            .unwrap();
        let source = resources
            .source(resource)
            .unwrap();
        self.with_tty(key, |tty| {
            tty.native_mut()
                .register(source, Rc::new(TransportProgress::default()));
        });
    }

    /// A named session with status and locking off and no creation pin, as the root `session` fixture leaves it;
    /// built with the mux data steps, so the ui status cache the server use case fills is absent.
    pub(crate) fn session(&self, name: &[u8]) -> SessionKey {
        let sessions = Sessions::new(self.mux());
        let key = sessions.register_session(quiet_session_init(name));
        sessions.finish_session_creation(key);
        sessions.unpin(key, b"fixture");
        key
    }

    /// Builds a window with three ordered panes through the same data steps as server creation.
    pub(crate) fn link_window(&self, session: SessionKey, index: i32, name: &[u8]) -> WinLinkKey {
        install_non_command_defaults(
            self.mux()
                .globals(),
        );
        let windows = Windows::new(self.mux());
        let window = windows.register_window(80, 24, 0, 0);
        windows.finish_window_creation(window);
        windows.commit_name(window, name.into());
        let mut previous = None;
        for _ in 0..3 {
            previous = Some(self.add_pane(window, previous));
        }
        let first = self
            .mux()
            .with_registry(|models| {
                models
                    .window(window)
                    .unwrap()
                    .panes()[0]
            });
        windows.commit_active_pane(window, first);
        let sessions = Sessions::new(self.mux());
        let link = sessions
            .link_window(session, window, index)
            .unwrap();
        if self
            .mux()
            .with_registry(|models| {
                models
                    .session(session)
                    .unwrap()
                    .current_key()
                    .is_none()
            })
        {
            sessions.commit_current(session, Some(link));
        }
        link
    }

    /// Registers and initializes a pane without UI, processes or terminal emulation shortcuts.
    pub(crate) fn add_pane(&self, window: WindowKey, other: Option<PaneKey>) -> PaneKey {
        let panes = Panes::new(self.mux());
        let pane = panes.register_pane(window, other, 0, Default::default());
        panes.finish_pane(pane, Style::default(), self.screen_resources())
    }

    /// Writes a screen using the production writer; an optional pane target forwards emitted commands to a client.
    pub(crate) fn write_screen(
        &self,
        screen: &mut Screen,
        target: Option<(ClientKey, PaneKey)>,
        write: impl FnOnce(&mut ScreenWriter<'_>),
    ) {
        let emulator = EmulatorState::new(default_emulator_settings());
        let output = FixtureScreenOutput {
            fixture: self,
            target,
        };
        let pane = target.map(|(_, key)| {
            self.mux()
                .with_registry(|models| {
                    let pane = models
                        .pane(key)
                        .unwrap();
                    let window = pane
                        .window_key()
                        .unwrap();
                    PaneFacts {
                        id: pane.id(),
                        position: Point::default(),
                        size: Size {
                            width: screen
                                .grid()
                                .width(),
                            height: screen
                                .grid()
                                .height(),
                        },
                        window_size: models
                            .window(window)
                            .unwrap()
                            .size(),
                        window,
                        window_pixels: Size::default(),
                        scrollbar_visible: false,
                        scrollbar_overlay: false,
                        mode_active: false,
                    }
                })
        });
        let borrow = WriterBorrow::new(
            &self
                .stores
                .screens,
            &emulator,
            &self
                .stores
                .ranks,
            self.stores
                .turn_time
                .now(),
            &output,
            HistoryClock {
                current_time: 0,
                start_time_seconds: 0,
            },
            pane,
        );
        let mut writer = match target {
            Some((_, pane)) => ScreenWriter::start_pane(borrow, pane, screen),
            None => ScreenWriter::start(borrow, screen),
        };
        write(&mut writer);
        writer.finish();
    }

    /// Lends a client's terminal.
    pub(crate) fn with_tty<R>(&self, key: ClientKey, use_tty: impl FnOnce(&mut Tty) -> R) -> R {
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
    pub(crate) fn bytes(&self, key: ClientKey) -> Vec<u8> {
        let length = self.with_tty(key, |tty| tty.output_len());
        if length == 0 {
            return Vec::new();
        }
        local_runtime::run_local(|| async {
            let (socket, mut peer) = UnixStream::pair().unwrap();
            peer.set_nonblocking(true)
                .unwrap();
            let mut resources = IoResources::default();
            let resource = resources
                .try_register(UnregisteredResource::fd(socket.into()))
                .unwrap();
            let source = resources
                .source(resource)
                .unwrap();
            let lease = resources
                .try_lease_pollable(resource)
                .unwrap();
            let (sender, receiver) = tty_output_channel();
            let progress = Rc::new(TransportProgress::default());
            let (cancel, cancelled) = watch::channel(false);
            let (events, _events_received) = tty_event_channel();
            let (data, _data_received) = data_entry();
            let timers = self
                .borrow()
                .tty_timers();
            self.with_tty(key, |tty| {
                TtyDriver::commit_start(
                    tty,
                    timers,
                    source,
                    sender,
                    Rc::clone(&progress),
                    cancel.clone(),
                    false,
                );
                tty.submit_output();
            });
            let task = task::spawn_local(
                TtyTransport::new(
                    source,
                    lease,
                    receiver,
                    events,
                    cancelled,
                    progress,
                    ResourceFlowProducer::new(source, data),
                )
                .run(),
            );
            let bytes = time::timeout(Duration::from_secs(2), async {
                let mut bytes = Vec::new();
                while bytes.len() < length {
                    let mut buffer = [0; 4096];
                    match peer.read(&mut buffer) {
                        Ok(0) => panic!("terminal output closed before draining"),
                        Ok(count) => bytes.extend_from_slice(&buffer[..count]),
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => task::yield_now().await,
                        Err(error) => panic!("terminal output read failed: {error}"),
                    }
                }
                bytes
            })
            .await
            .unwrap();
            cancel.send_replace(true);
            time::timeout(Duration::from_secs(2), task)
                .await
                .unwrap()
                .unwrap();
            bytes
        })
        .unwrap()
    }
}

/// Test-side output adapter: detached writes must not emit; pane commands use the real client output path.
struct FixtureScreenOutput<'a> {
    fixture: &'a ClientFixture,
    target: Option<(ClientKey, PaneKey)>,
}

impl ScreenOutput for FixtureScreenOutput<'_> {
    fn install_pane_target(&self, context: &mut DrawingContext, _: PaneKey) {
        *context.defaults_mut() = GRID_DEFAULT_CELL;
        context
            .visible_rect_mut()
            .size = context.size();
    }
    fn pane_needs_sync(&self, _: PaneKey) -> bool {
        false
    }
    fn send(
        &self,
        _: &mut WriterDispatchState,
        _: &mut WriterScreen<'_>,
        command: ScreenOutputCommand<'_>,
        context: &mut DrawingContext,
    ) {
        let (client, _) = self
            .target
            .expect("detached writer must not emit");
        let (_, damage) = self
            .fixture
            .borrow()
            .output()
            .send_drawing(client, command, context);
        assert!(damage.is_none(), "fixture command requested redraw");
    }
    fn dispatch_or_redraw(
        &self,
        state: &mut WriterDispatchState,
        screen: &mut WriterScreen<'_>,
        context: &mut DrawingContext,
        command: ScreenOutputCommand<'_>,
        _: Redraw,
    ) {
        self.send(state, screen, command, context);
    }
    fn pane_is_obscured(&self, _: PaneKey) -> bool {
        false
    }
    fn pane_offset(&self, _: PaneKey) -> Point<i32> {
        Point::default()
    }
    fn cursor_moved(&self, _: PaneKey) {}
    fn uncovered_ranges(
        &self,
        _: PaneKey,
        _: &mut WriterScreen<'_>,
        x: i32,
        _: i32,
        width: u32,
    ) -> DrawingRanges {
        let mut ranges = DrawingRanges::new();
        ranges.push(x as u32..x as u32 + width);
        ranges
    }
    fn redraw_line(
        &self,
        _: &mut WriterDispatchState,
        _: &mut WriterScreen<'_>,
        _: &mut DrawingContext,
        _: u32,
    ) {
        panic!("unexpected line redraw")
    }
    fn redraw_pane(&self, _: &mut WriterDispatchState, _: &mut WriterScreen<'_>, _: &mut DrawingContext) {
        panic!("unexpected pane redraw")
    }
    fn redraw(&self, _: &DrawingContext, _: u32, _: u32) {
        panic!("unexpected redraw")
    }
    fn send_sync_scroll(
        &self,
        _: &mut WriterDispatchState,
        _: &mut WriterScreen<'_>,
        _: &mut DrawingContext,
        _: u32,
    ) {
        panic!("unexpected synchronized scroll")
    }
}

/// Builds an empty capability set via discovery, then removes the two required discovery capabilities.
pub(crate) fn empty_term(state: &TtyState, name: &[u8]) -> Box<TermCaps> {
    let mut terminal = ClientTerminal::new();
    let capabilities = [BString::from("clear=clear"), BString::from("cup=cursor")];
    let input = TermDiscoveryInput {
        client_name: b"fixture",
        name,
        capabilities: &capabilities,
        colorterm: None,
        configured_features: Vec::new(),
        overrides: Vec::new(),
    };
    let mut term = tty_term_create(state, &mut terminal, input)
        .term
        .unwrap();
    term.apply(b"clear@", false);
    term.apply(b"cup@", false);
    term
}

/// Decodes a real socket frame, including descriptor ownership, through the production peer reader.
pub(crate) fn received_message(
    header: FrameHeader,
    payload: &[u8],
    descriptor: Option<Descriptor<OwnedFd>>,
) -> PeerMessage {
    let receive = || {
        local_runtime::run_local(|| async {
            let (socket, peer) = UnixStream::pair().unwrap();
            peer.set_write_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let ready = Arc::new(EndpointReadyQueue::default());
            let mut resources = IoResources::default();
            let mut peers = Peers::new(Arc::clone(&ready));
            let receiver = peers
                .add_peer_fd(socket.into(), &mut resources)
                .unwrap();
            let encoded = header.encode(payload.len(), descriptor.is_some());
            let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
            let mut ancillary = SendAncillaryBuffer::new(&mut space);
            let descriptors = descriptor
                .as_ref()
                .map(|descriptor| [descriptor.as_fd()]);
            if let Some(descriptors) = descriptors.as_ref() {
                assert!(ancillary.push(SendAncillaryMessage::ScmRights(descriptors)));
            }
            let count = sendmsg(
                &peer,
                &[io::IoSlice::new(&encoded), io::IoSlice::new(payload)],
                &mut ancillary,
                SendFlags::empty(),
            )
            .unwrap();
            assert_eq!(count, encoded.len() + payload.len());

            time::timeout(Duration::from_secs(2), async {
                loop {
                    poll_fn(|context| ready.poll_ready(context)).await;
                    // Pop before service so another partial read can queue a fresh wakeup.
                    let _ = ready.pop();
                    assert_ne!(
                        peers
                            .read_peer(receiver.id())
                            .unwrap(),
                        PeerRead::Eof,
                        "fixture peer closed before a complete frame arrived"
                    );
                    if let Some(message) = peers
                        .next_frame(receiver.id())
                        .unwrap()
                    {
                        break message;
                    }
                }
            })
            .await
            .expect("timed out receiving complete fixture frame")
        })
        .unwrap()
    };
    // Descriptor witnesses count on the thread that builds them, so receive here unless a test runtime is
    // already driving this thread; nesting its driver is impossible, so only then use a helper thread.
    if Handle::try_current().is_err() {
        return receive();
    }
    thread::scope(|scope| {
        scope
            .spawn(receive)
            .join()
            .unwrap()
    })
}

/// A real peer whose remote end is already closed, without an outbound driver.
pub(crate) fn closed_sender(peers: &mut Peers, resources: &mut IoResources) -> PeerSender {
    let (socket, peer) = UnixStream::pair().unwrap();
    let sender = peers
        .add_peer_fd(socket.into(), resources)
        .unwrap();
    drop(peer);
    sender
}

/// Installs schema defaults without introducing command parsing into client tests.
pub(crate) fn install_non_command_defaults(globals: &ConfigGlobals) {
    for definition in OPTIONS_TABLE {
        if definition
            .kind
            .is_command()
        {
            continue;
        }
        let store = if definition
            .scope
            .contains(OptionScope::SERVER)
        {
            globals.global_options()
        } else if definition
            .scope
            .contains(OptionScope::SESSION)
        {
            globals.global_session_options()
        } else {
            globals.global_window_options()
        };
        store
            .borrow_mut()
            .set_default(definition, None);
    }
}

/// Private backing for the public process-I/O constructor; channel receivers keep their routes open.
struct ProcessIoState {
    resources: IoResources,
    data_sender: DataEntrySender,
    _data_receiver: DataEntryReceiver,
    job_sender: JobEventSender,
    _job_receiver: JobEventReceiver,
    endpoint_ready: Arc<EndpointReadyQueue>,
    turn_requested: bool,
    jobs: JobRegistry,
    tasks: JoinSet<IoTaskExit>,
}

impl ProcessIoState {
    fn new() -> Self {
        let (data_sender, data_receiver) = data_entry();
        let (job_sender, job_receiver) = job_event_channel();
        Self {
            resources: IoResources::default(),
            data_sender,
            _data_receiver: data_receiver,
            job_sender,
            _job_receiver: job_receiver,
            endpoint_ready: Arc::default(),
            turn_requested: false,
            jobs: JobRegistry::default(),
            tasks: JoinSet::new(),
        }
    }

    fn io(&mut self) -> JobIo<'_> {
        let io = IoContext::new(
            &mut self.resources,
            &mut self.tasks,
            &self.data_sender,
            &self.endpoint_ready,
            &mut self.turn_requested,
        );
        JobIo::new(io, &mut self.jobs, &self.job_sender)
    }

    fn endpoint_ready(&self) -> &Arc<EndpointReadyQueue> {
        &self.endpoint_ready
    }
}

impl Default for ClientFixture {
    fn default() -> Self {
        Self::new()
    }
}

impl ClientIoFixture {
    /// A fresh outbound half for a layer above that pairs it with its own stores, as the role driver pairs with the
    /// root.
    pub(crate) fn new() -> Self {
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
    pub(crate) fn io_context(&mut self) -> FixtureIo<'_> {
        FixtureIo::new(&mut self.io_state, &self.file_events)
    }

    /// Borrows I/O views alongside the peer table for operations that need both owners.
    pub(crate) fn io_context_and_peers(&mut self) -> (FixtureIo<'_>, &mut Peers) {
        (FixtureIo::new(&mut self.io_state, &self.file_events), &mut self.peers)
    }

    /// Creates the production client and its peer, without the server's ui companion. Requires an entered runtime.
    pub(crate) fn connect(&mut self, clients: ClientBorrow<'_>, fd: OwnedFd) -> ClientKey {
        let mut io = FixtureIo::new(&mut self.io_state, &self.file_events);
        super::lifecycle::create_client_from_fd(clients, fd, &mut self.peers, io.process_io())
    }

    /// Writes only this peer's accepted output, with a two-second total deadline. Missing/terminal peers fail.
    /// Readiness is only a wakeup: no inbound dispatch, file completion delivery, task or process-exit shortcut runs.
    pub(crate) async fn flush_outbound(&mut self, id: PeerId) -> io::Result<()> {
        let ready = self
            .io_state
            .endpoint_ready();
        let deadline = time::Instant::now() + Duration::from_secs(2);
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
            time::timeout_at(deadline, poll_fn(|context| ready.poll_ready(context)))
                .await
                .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "fixture outbound flush timed out"))?;
        }
    }
}

impl Default for ClientIoFixture {
    fn default() -> Self {
        Self::new()
    }
}

/// A named session's creation inputs with the status line and locking off, the fixtures' session shape.
pub(crate) fn quiet_session_init(name: &[u8]) -> SessionInit<'_> {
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
pub(crate) fn insert_client(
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
