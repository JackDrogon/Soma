//! Fixtures for tests that need the server's inputs.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::future::poll_fn;
use std::io::{Read, Seek};
use std::num::NonZeroU64;
use std::ops::Deref;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant as StdInstant;
use std::{fs, io, str, thread};

use bstr::BString;
use jiff::Timestamp;
use soma_buffer::paste_store::BufferState;
use soma_cell::geometry::Size;
use soma_client::client_borrow::{ClientBorrow, ClientBorrowInit};
use soma_client::client_flags::ClientFlags;
use soma_client::client_state::ClientState;
use soma_client::client_view::ClientView;
use soma_client::file::client_file_owners::ClientFileOwners;
use soma_client::file::file_transport::{FileEventReceiver, FileEventSender, file_event_channel};
use soma_client::{client_messages, lifecycle};
use soma_config::config_globals::ConfigGlobals;
use soma_config::config_state::ConfigState;
use soma_config::key_bindings::key_bindings::KeyBindings;
use soma_config::options;
use soma_config::options::option_def::OptionDef;
use soma_config::options::option_effects::OptionEffects;
use soma_config::options::option_owner::OptionOwner;
use soma_config::options::schema::OptionScope;
use soma_config::options::table::OPTIONS_TABLE;
use soma_control::control_clients::ControlClients;
use soma_control::control_store::ControlStore;
use soma_emulator::emulator_state::EmulatorState;
use soma_emulator::input::parser::input_parser::InputOwner;
use soma_emulator::input::parser::input_parser_handle::InputParserHandle;
use soma_emulator::pane_screen_store::PaneScreenStore;
use soma_emulator::pane_screens::ScreenFlags;
use soma_emulator::style_links::StyleHyperlinkStore;
use soma_error::error::NumberRefusal;
use soma_events::event_dispatch_state::EventDispatchState;
use soma_events::event_monitor_state::EventMonitorState;
use soma_events::events_borrow::EventsBorrow;
use soma_events::hooks::hook_monitor_registry::HookMonitorRegistry;
use soma_events::monitor::monitor_borrow::MonitorBorrow;
use soma_events::payload::notification::Notification;
use soma_format::format_borrow::{FormatBorrow, FormatBorrowInit};
use soma_format::format_start_state::FormatStartState;
use soma_format::format_tree::{FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_format::jobs::format_job_store::FormatJobStore;
use soma_grid::hyperlinks::HyperlinkStore;
use soma_id::model_key;
use soma_id::model_key::{ClientKey, PaneKey, SessionKey, WindowKey};
use soma_id::queue_item::QueueItemId;
use soma_id::root_id::RootId;
use soma_job::job_io::JobIo;
use soma_job::job_registry::JobRegistry;
use soma_job::job_requests::JobRequests;
use soma_job::job_transport::{JobEventReceiver, JobEventSender, job_event_channel};
use soma_log::text_diagnostics::LoggedCharacterTable;
use soma_mux::deferred_free::{DeferredFree, DeferredFreeQueue};
use soma_mux::emulator_settings;
use soma_mux::layout::layout_arguments::LayoutArguments;
use soma_mux::layout::layout_tree::layout_floating_pane;
use soma_mux::mux_borrow::{MuxBorrow, MuxBorrowInit};
use soma_mux::mux_state::MuxState;
use soma_mux::mux_timer::MuxTimerOwner;
use soma_mux::session::sessions::{SessionInit, Sessions};
use soma_mux::window::flags::PaneFlags;
use soma_mux::window::layout_types::LayoutGeometry;
use soma_mux::window::windows::Windows;
use soma_pane_io::pane_streams::PaneStreamState;
use soma_pane_process::pane_processes::PaneProcessState;
use soma_platform::account::HomeDirectory;
use soma_platform::pty;
use soma_queue::queue_store::QueueStore;
use soma_queue::wait_state::WaitState;
use soma_resource::handle::{Handle, Ref};
use soma_resource::io::Io;
use soma_resource::kind::Pty;
use soma_runtime::flow::core_flow_state::IoTaskExit;
use soma_runtime::flow::data_entry_receiver::{DataEntryReceiver, data_entry};
use soma_runtime::flow::data_entry_sender::DataEntrySender;
use soma_runtime::io_context::IoContext;
use soma_runtime::io_resources::io_resources::IoResources;
use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
use soma_runtime::stream::pty_stream::PtyStream;
use soma_runtime::{runtime_startup, witness};
use soma_test_harness::child_run;
use soma_text::width::width_table::WidthTable;
use soma_time::time_locale::TimeLocale;
use soma_timer::deadlines::DispatchOrders;
use soma_timer::turn_time::TurnTime;
use soma_tmux_transport::peers::{PeerId, PeerWrite, Peers};
use soma_tty::driver::terminal_modes;
use soma_tty::driver::tty_transport::{TtyEventReceiver, TtyEventSender, tty_event_channel};
use soma_tty::term::TermCaps;
use soma_tty::tty_state::TtyState;
use soma_turn::deferred_frees::DeferredFrees;
use soma_turn::pending_work::PendingWork;
use soma_turn::turn_clock::TurnClock;
use soma_ui::client_view_store::ClientViewStore;
use soma_ui::pane_ui_state::PaneUiState;
use soma_ui::prompt::history::PromptHistory;
use soma_ui::status::message_log::MessageLog;
use soma_ui::ui_borrow::{UiBorrow, UiBorrowInit};
use soma_ui::ui_timer::UiTimerTable;
use soma_ui::window_ui_state::WindowUiState;
use tokio::runtime::Runtime;
use tokio::sync::oneshot;
use tokio::task::JoinSet;
use tokio::time::{self, Duration};

use crate::event_dispatch::SinkExecutor;
use crate::server_borrow::ServerBorrow;
use crate::server_io::ServerIo;
use crate::server_state::ServerState;
use crate::{
    client_lifecycle, client_requests, client_terminal as server_client_terminal, event_dispatch, layout_fix,
    pane_create, pane_input, session_lifecycle, session_links, terminal_viewport,
    window_lifecycle as server_window_lifecycle,
};

/// Production stores in the role root's destruction order, without lower-layer test fixtures.
/// Scenes are built with the real server use cases; the I/O half is the separate [`ServerIoFixture`].
pub(crate) struct ServerFixture {
    hook_monitors: HookMonitorRegistry,
    windows: WindowUiState,
    process: PaneProcessState,
    streams: PaneStreamState,
    mux: MuxState,
    screens: PaneScreenStore,
    panes: PaneUiState,
    controls: ControlStore,
    clients: ClientState,
    views: ClientViewStore,
    monitors: EventMonitorState,
    files: ClientFileOwners,
    jobs: FormatJobStore,
    ranks: DispatchOrders,
    emulator: EmulatorState,
    deferred: DeferredFrees<DeferredFree>,
    starts: FormatStartState,
    job_requests: JobRequests,
    pending: PendingWork,
    next_mode_instance: Cell<u64>,
    ui_timers: UiTimerTable,
    state: ServerState,
    clock: TurnClock,
    turn_time: TurnTime,
    globals: ConfigGlobals,
    start_time: Cell<Timestamp>,
    socket_path: RefCell<BString>,
    home: HomeDirectory,
    buffers: BufferState,
    config: ConfigState,
    bindings: KeyBindings,
    tty: TtyState,
    dispatch: EventDispatchState,
    wait: WaitState,
    widths: Rc<WidthTable>,
    characters: Rc<LoggedCharacterTable>,
    style_links: StyleHyperlinkStore,
    hyperlinks: Rc<RefCell<HyperlinkStore>>,
    queue: QueueStore,
    message_log: MessageLog,
    history: PromptHistory,
    control_outputs: RefCell<Vec<(ClientKey, File)>>,
    sinks: &'static SinkExecutor,
}

/// Keeps the existing scene-building surface over this fixture's own production stores.
pub(crate) struct UiFixture<'a> {
    server: &'a ServerFixture,
    input: UiBorrow<'a>,
}

impl UiFixture<'_> {
    pub(crate) fn client(&self, name: &[u8]) -> ClientKey {
        self.client_with(name, ClientFlags::empty(), None)
    }

    pub(crate) fn client_with(&self, name: &[u8], flags: ClientFlags, session: Option<SessionKey>) -> ClientKey {
        register_client(
            self.server
                .borrow(),
            name,
            flags,
            session,
        )
    }
}

impl<'a> Deref for UiFixture<'a> {
    type Target = UiBorrow<'a>;

    fn deref(&self) -> &Self::Target {
        &self.input
    }
}

/// The outbound half a role driver holds beside the root: peer table, process I/O and event routes.
/// Separate from [`ServerFixture`] so a test holds the server bundle and the I/O view at once.
pub(crate) struct ServerIoFixture {
    peers: Peers,
    resources: IoResources,
    tasks: JoinSet<IoTaskExit>,

    jobs: JobRegistry,
    data: DataEntrySender,
    _data_receiver: DataEntryReceiver,
    job_events: JobEventSender,
    _job_receiver: JobEventReceiver,
    ready: Arc<EndpointReadyQueue>,
    turn_requested: bool,
    file_events: FileEventSender,
    _file_receiver: FileEventReceiver,
    tty_events: TtyEventSender,
    // Retain the receiving half so the terminal event route stays open.
    _tty_receiver: TtyEventReceiver,
}

impl DeferredFreeQueue for ServerFixture {
    fn defer_free(&self, deferred: DeferredFree) {
        self.deferred
            .push(deferred, &self.pending);
    }
}

impl ServerFixture {
    /// Fresh stores without option defaults, as an empty role root starts them, with the server's recipients.
    pub(crate) fn new() -> Self {
        Self::with_sinks(&event_dispatch::SINKS)
    }

    /// Fresh stores whose notifications reach recipients through `sinks`: a test observes or reenters at a
    /// dispatch point by registering a real recipient and binding its kind to the test's own function.
    pub(crate) fn with_sinks(sinks: &'static SinkExecutor) -> Self {
        let widths = Rc::new(WidthTable::default());
        let hyperlinks = Rc::new(RefCell::new(HyperlinkStore::new(Rc::clone(&widths))));
        Self {
            hook_monitors: HookMonitorRegistry::default(),
            windows: WindowUiState::new(),
            process: PaneProcessState::new(),
            // The fixture owns the table shared by its pane handles and their pumps.
            streams: PaneStreamState::new(Rc::new(Io::default())),
            mux: MuxState::new(),
            screens: PaneScreenStore::default(),
            panes: PaneUiState::new(),
            controls: ControlStore::new(),
            clients: ClientState::new(),
            views: ClientViewStore::new(),
            monitors: EventMonitorState::new(),
            files: ClientFileOwners::new(),
            jobs: FormatJobStore::new(),
            ranks: DispatchOrders::default(),
            emulator: EmulatorState::new(emulator_settings::default_emulator_settings()),
            deferred: DeferredFrees::default(),
            starts: FormatStartState::new(),
            job_requests: JobRequests::new(),
            pending: PendingWork::default(),
            next_mode_instance: Cell::new(1),
            ui_timers: UiTimerTable::default(),
            state: ServerState::new(),
            clock: TurnClock::default(),
            turn_time: TurnTime::new(StdInstant::now()),
            globals: ConfigGlobals::new(),
            start_time: Cell::new(Timestamp::UNIX_EPOCH),
            socket_path: RefCell::default(),
            home: HomeDirectory::default(),
            buffers: BufferState::default(),
            config: ConfigState::new(),
            bindings: KeyBindings::new(),
            tty: TtyState::new(),
            dispatch: EventDispatchState::new(),
            wait: WaitState::new(),
            widths,
            characters: Rc::new(LoggedCharacterTable::default()),
            style_links: StyleHyperlinkStore::with_store(Rc::clone(&hyperlinks)),
            hyperlinks,
            queue: QueueStore::new(),
            message_log: MessageLog::new(),
            history: PromptHistory::new(),
            control_outputs: RefCell::new(Vec::new()),
            sinks,
        }
    }

    /// The reclamation queue the driver would drain at its next safe point.
    pub(crate) fn deferred_frees(&self) -> &DeferredFrees<DeferredFree> {
        &self.deferred
    }

    /// The server bundle over this fixture's stores, assembled as the role root assembles it.
    pub(crate) fn borrow(&self) -> ServerBorrow<'_> {
        ServerBorrow::new(self.ui_borrow(), &self.controls, &self.wait, &self.state, self.sinks)
    }

    /// Lends the same presentation and lower-context stores as the server bundle.
    pub(crate) fn ui(&self) -> UiFixture<'_> {
        UiFixture {
            server: self,
            input: self.ui_borrow(),
        }
    }

    /// Starts an identified client on a real file so protocol ordering is observable without private queues.
    pub(crate) fn control_client(
        &self,
        name: &[u8],
        flags: ClientFlags,
        session: Option<SessionKey>,
    ) -> ClientKey {
        use soma_client::client_messages::ClientIdentify;
        use soma_runtime::witness::descriptor::Descriptor;

        let key = register_client(self.borrow(), name, flags, session);
        let root = child_run::new_run_root("server-control");
        let path = root.join("stdout");
        let output = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap();
        fs::remove_file(path).unwrap();
        let identify = ClientIdentify::new(
            self.borrow()
                .clients(),
            key,
        );
        identify.stdin(Some(Descriptor::owned(
            File::open("/dev/null")
                .unwrap()
                .into(),
        )));
        identify.stdout(Some(Descriptor::owned(
            output
                .try_clone()
                .unwrap()
                .into(),
        )));
        ControlClients::new(
            self.borrow()
                .control(),
        )
        .context(key)
        .start();
        self.control_outputs
            .borrow_mut()
            .push((key, output));
        key
    }

    /// Flushes production control output and reads the client's cumulative raw protocol lines.
    pub(crate) fn control_replies(&self, key: ClientKey) -> Vec<Vec<u8>> {
        ControlClients::new(
            self.borrow()
                .control(),
        )
        .dispatch();
        let mut outputs = self
            .control_outputs
            .borrow_mut();
        let (_, output) = outputs
            .iter_mut()
            .find(|(client, _)| *client == key)
            .unwrap();
        output
            .rewind()
            .unwrap();
        let mut bytes = Vec::new();
        output
            .read_to_end(&mut bytes)
            .unwrap();
        if bytes.is_empty() {
            return Vec::new();
        }
        let lines = bytes
            .strip_suffix(b"\n")
            .unwrap();
        lines
            .split(|byte| *byte == b'\n')
            .map(<[u8]>::to_vec)
            .collect()
    }

    fn ui_borrow(&self) -> UiBorrow<'_> {
        let mux = MuxBorrow::new(MuxBorrowInit {
            mux: &self.mux,
            process: &self.process,
            streams: &self.streams,
            ranks: &self.ranks,
            turn_time: &self.turn_time,
            globals: &self.globals,
            screens: &self.screens,
            widths: &self.widths,
            deferred_frees: self,
        });
        let clients = ClientBorrow::new(ClientBorrowInit {
            mux,
            clients: &self.clients,
            files: &self.files,
            queue: &self.queue,
            bindings: &self.bindings,
            characters: &self.characters,
            config: &self.config,
            tty: &self.tty,
            pending_work: &self.pending,
            clock: &self.clock,
            home: &self.home,
            root: RootId::from_raw(NonZeroU64::MIN),
        });
        let formats = FormatBorrow::new(FormatBorrowInit {
            clients,
            jobs: &self.jobs,
            starts: &self.starts,
            job_requests: &self.job_requests,
            buffers: &self.buffers,
            time_locale: &TimeLocale::POSIX,
            start_time: &self.start_time,
            socket_path: &self.socket_path,
            style_links: &self.style_links,
            presentation: &self.panes,
        });
        let events =
            EventsBorrow::new(MonitorBorrow::new(formats, &self.monitors), &self.dispatch, &self.hook_monitors);
        UiBorrow::new(UiBorrowInit {
            events,
            panes: &self.panes,
            windows: &self.windows,
            views: &self.views,
            history: &self.history,
            message_log: &self.message_log,
            emulator: &self.emulator,
            hyperlinks: &self.hyperlinks,
            next_mode_instance: &self.next_mode_instance,
            timers: &self.ui_timers,
        })
    }
}

impl Default for ServerFixture {
    fn default() -> Self {
        Self::new()
    }
}

impl ServerIoFixture {
    /// An empty peer table and process I/O with a fresh terminal event route. No tasks are spawned.
    pub(crate) fn new() -> Self {
        let ready = Arc::new(EndpointReadyQueue::default());
        let (data, data_receiver) = data_entry();
        let (job_events, job_receiver) = job_event_channel();
        let (file_events, file_receiver) = file_event_channel();
        let (tty_events, tty_receiver) = tty_event_channel();
        Self {
            peers: Peers::new(Arc::clone(&ready)),
            resources: IoResources::default(),
            tasks: JoinSet::new(),

            jobs: JobRegistry::default(),
            data,
            _data_receiver: data_receiver,
            job_events,
            _job_receiver: job_receiver,
            ready,
            turn_requested: false,
            file_events,
            _file_receiver: file_receiver,
            tty_events,
            _tty_receiver: tty_receiver,
        }
    }

    /// The server I/O view a role driver lends, without application state.
    pub(crate) fn io_context(&mut self) -> ServerIo<'_> {
        self.io_context_and_peers()
            .0
    }

    /// The server I/O view and the peer table at once, as the role driver splits them.
    pub(crate) fn io_context_and_peers(&mut self) -> (ServerIo<'_>, &mut Peers) {
        let io = IoContext::new(
            &mut self.resources,
            &mut self.tasks,
            &self.data,
            &self.ready,
            &mut self.turn_requested,
        );
        let process = JobIo::new(io, &mut self.jobs, &self.job_events);
        (ServerIo::new(process, &self.tty_events, &self.file_events), &mut self.peers)
    }

    /// Adopts a connected client socket the way the server adopts its starting client: the client layer's creation
    /// with its peer, then the server's presentation setup. Requires an entered runtime.
    pub(crate) fn connect(&mut self, server: &ServerFixture, fd: OwnedFd) -> ClientKey {
        let (mut io, peers) = self.io_context_and_peers();
        let key = lifecycle::create_client_from_fd(
            server
                .borrow()
                .clients(),
            fd,
            peers,
            io.process_io(),
        );
        client_lifecycle::initialize_view(server.borrow(), key);
        key
    }

    /// Identifies a registered client the way a client process with a terminal does (`MSG_IDENTIFY_STDIN` carrying
    /// `stdin`, then `MSG_IDENTIFY_DONE`), with the steps the connection's DONE runs in its order: commit the identity,
    /// install the terminal, resize, mark TERMINAL, client-created, paste expiry. Requires an entered runtime.
    ///
    /// # Panics
    /// Panics unless the client identifies as a terminal client with `EXIT` set: the connection then starts no
    /// configuration, which is the command layer's.
    pub(crate) fn identify_terminal(&mut self, server: &ServerFixture, key: ClientKey, stdin: OwnedFd) {
        use soma_client::client_messages::{ClientIdentify, IdentifiedClient};
        use soma_client::client_view::ClientView;
        use soma_events::payload::notification::Notification;

        let server = server.borrow();
        let clients = server.clients();
        ClientIdentify::new(clients, key).stdin(Some(witness::descriptor::Descriptor::owned(stdin)));
        let view = ClientView::new(clients, key);
        let IdentifiedClient::Terminal(stdin) = ClientIdentify::new(clients, key).finish() else {
            panic!("the fixture identifies terminal clients only");
        };
        let mut io = self.io_context();
        let io = io.io();
        let terminal =
            client_messages::install_identified_terminal(&view, stdin, io).expect("fixture terminal opens");
        if let Some(terminal) = terminal {
            server_client_terminal::resize(server, key, io.resources());
            terminal.finish(&view);
        }
        if view.read(|client| {
            client
                .flags()
                .intersects(ClientFlags::CONTROL | ClientFlags::TERMINAL)
        }) {
            event_dispatch::fire(
                server,
                Notification::ClientCreated(client_requests::client_notification(server, key)),
            );
        }
        assert!(
            !client_messages::finish_identified_client(&view),
            "an identified fixture client without EXIT would start configuration"
        );
    }

    /// Writes only this peer's accepted output, as the role driver's `flush_peer` does for one peer.
    pub(crate) async fn flush_peer(&mut self, id: PeerId) -> io::Result<()> {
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
            for _ in 0..self
                .ready
                .len()
            {
                let _ = self
                    .ready
                    .pop();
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
            time::timeout_at(
                deadline,
                poll_fn(|context| {
                    self.ready
                        .poll_ready(context)
                }),
            )
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "fixture outbound flush timed out"))?;
        }
    }
}

impl Default for ServerIoFixture {
    fn default() -> Self {
        Self::new()
    }
}

/// The root `refresh_settings`: fills sparse emulator defaults, then runs the production maintenance path.
pub(crate) fn refresh_settings(server: ServerBorrow<'_>) {
    let mux = server.mux();
    // Step 1: sparse fixtures install only the options their original behavior test needed.
    for definition in OPTIONS_TABLE {
        if !definition
            .effects
            .contains(OptionEffects::EMULATOR_SETTINGS)
        {
            continue;
        }
        let (owner, store) = if definition
            .scope
            .contains(OptionScope::SERVER)
        {
            (
                OptionOwner::Global,
                mux.globals()
                    .global_options(),
            )
        } else {
            (
                OptionOwner::GlobalWindow,
                mux.globals()
                    .global_window_options(),
            )
        };
        let missing = server
            .formats()
            .options(owner)
            .with_entry(
                definition
                    .name
                    .as_bytes(),
                |entry| entry.is_none(),
            );
        if missing {
            store
                .borrow_mut()
                .set_default(definition, None);
        }
    }
    // Step 2: publish through the same global and per-pane fan-out as a production option commit.
    crate::option_changes::OptionChanges::new(server).refresh_emulator_settings();
}

/// Registers a parser through its production owner; replies use the pane endpoint.
pub(crate) fn reply_parser(server: ServerBorrow<'_>, owner: InputOwner) -> InputParserHandle {
    server.with_input(None, |input| InputParserHandle::new(input, owner))
}

/// Builds the root `PaneFixture` scene, leaving option ownership and output transcripts to its caller.
pub(crate) fn build_pane_scene(server: ServerBorrow<'_>, client_count: usize) -> (PaneKey, Vec<ClientKey>) {
    let mux = server.mux();
    let globals = mux.globals();
    install_non_command_defaults(globals);
    globals
        .global_session_options()
        .borrow_mut()
        .set_number(b"status", 0);
    let window = server_window_lifecycle::create_window(server, 20, 5, 0, 0);
    let pane = pane_create::add_pane(server, window, None, 0, Default::default());
    layout_fix::init(server, window, pane);
    let session = session_lifecycle::create_session(
        server,
        SessionInit {
            prefix: None,
            name: Some(b"input-fixture"),
            cwd: None,
            environment: Box::default(),
            options: Box::new(options::option_store::OptionStore::new(Some(OptionScope::SESSION))),
            termios: None,
        },
    );
    let link = session_links::attach(server, session, window, 0).unwrap();
    mux.with_registry_mut(|registry| {
        registry
            .session_mut(session)
            .unwrap()
            .set_current_key(Some(link));
    });
    let clients: Vec<_> = (0..client_count)
        .map(|_| {
            let key = register_client(server, b"input-fixture", ClientFlags::TERMINAL, Some(session));
            let mut term = empty_term(
                server
                    .clients()
                    .tty(),
                b"test",
            );
            for capability in [
                b"cup=C%i%p1%d;%p2%d;".as_slice(),
                b"el=E",
                b"sgr0=Z",
                b"setaf=F%p1%d;",
                b"Sync=S%p1%d;",
                b"smcup=A",
                b"rmcup=a",
            ] {
                term.apply(capability, false);
            }
            server
                .clients()
                .with_clients_mut(|clients| {
                    let client = clients
                        .client_mut(key)
                        .unwrap();
                    let tty = client.tty_mut();
                    tty.set_size(
                        Size {
                            width: 20,
                            height: 5,
                        },
                        tty.cell_pixels(),
                    );
                    tty.install_term(term);
                });
            // The viewport covers the whole terminal; the redraw it requests has already run.
            terminal_viewport::update_client(server, key);
            server
                .clients()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(key)
                        .unwrap()
                        .apply_flags(ClientFlags::empty(), ClientFlags::ALL_REDRAW);
                });
            key
        })
        .collect();
    let parser = reply_parser(server, InputOwner::Pane(pane));
    mux.with_registry_and_screens_mut(|_, screens| {
        let previous = screens
            .get_mut(pane)
            .unwrap()
            .install_input_parser(parser);
        assert!(previous.is_none());
    });
    mux.screens()
        .remove_flags(pane, ScreenFlags::REDRAW);
    (pane, clients)
}

/// Releases the root `PaneFixture` scene's parser and clients, preserving its parser-count checks.
pub(crate) fn release_pane_scene(server: ServerBorrow<'_>, pane: PaneKey, clients: &[ClientKey]) {
    let parser = server
        .mux()
        .with_registry_and_screens_mut(|_, screens| {
            screens
                .get_mut(pane)
                .unwrap()
                .take_input_parser()
        });
    if let Some(parser) = parser {
        let owner = parser.owner();
        server.with_input(Some(pane), |input| parser.release(input));
        assert!(
            server
                .ui()
                .emulator()
                .with_input_parser(owner, |_| ())
                .is_none()
        );
    }
    for &client in clients {
        server
            .clients()
            .with_clients_mut(|clients| assert!(clients.detach_client(client)));
        ClientView::new(server.clients(), client).release();
        client_lifecycle::free_deferred(server, client);
    }
}

/// The root `PaneFixture` over a server fixture, with cumulative in-memory terminal transcripts.
pub(crate) struct PaneFixture {
    options: ScreenOptions,
    pane: PaneKey,
    clients: Vec<ClientKey>,
    transcripts: RefCell<Vec<Vec<u8>>>,
    reply_peer: RefCell<File>,
    reply_runtime: Runtime,
}

impl PaneFixture {
    /// Builds the root pane scene with `client_count` terminal clients.
    pub(crate) fn new(client_count: usize) -> Self {
        Self::from_options(client_count, ScreenOptions::install())
    }

    /// Builds a pane scene with synchronous recipients supplied by its test.
    pub(crate) fn with_sinks(client_count: usize, sinks: &'static SinkExecutor) -> Self {
        Self::from_options(client_count, ScreenOptions::with_sinks(sinks))
    }

    fn from_options(client_count: usize, options: ScreenOptions) -> Self {
        let (pane, clients) = build_pane_scene(
            options
                .fixture()
                .borrow(),
            client_count,
        );
        let (master, slave) = pty::open_pty(None, None)
            .unwrap()
            .into_parts();
        let reply_runtime = runtime_startup::build_current_thread().unwrap();
        let fixture = Self {
            options,
            pane,
            clients,
            transcripts: RefCell::new(vec![Vec::new(); client_count]),
            reply_peer: RefCell::new(raw_reply_peer(slave)),
            reply_runtime,
        };
        fixture.install_reply_pty(master);
        fixture
    }

    /// The server fixture that replaces the root fixture's `core()`.
    pub(crate) fn fixture(&self) -> &ServerFixture {
        self.options
            .fixture()
    }

    /// The scene's pane, as in the root fixture.
    pub(crate) fn pane(&self) -> PaneKey {
        self.pane
    }

    /// Registers reply streams with the reactor driven by synchronous reply observation.
    pub(crate) fn install_reply_pty(&self, master: OwnedFd) {
        let _entered = self
            .reply_runtime
            .enter();
        let mux = self
            .fixture()
            .borrow()
            .mux();
        let streams = mux.streams();
        let handle = open_pty(streams, master);
        let previous = mux
            .with_pane_process_mut(self.pane, |record| {
                let previous = record
                    .io_mut()
                    .take_pty(streams.gates());
                record
                    .io_mut()
                    .install_pty(handle, streams.gates());
                previous
            })
            .unwrap();
        drop(previous);
    }

    /// Keeps reply observation on the new PTY when a test replaces the pane's stream.
    pub(crate) fn replace_reply_peer(&self, slave: OwnedFd) {
        *self
            .reply_peer
            .borrow_mut() = raw_reply_peer(slave);
    }

    /// Parses bytes through the production pane-input path, as in the root fixture.
    pub(crate) fn parse(&self, bytes: &[u8]) {
        pane_input::parse_buffer(
            self.fixture()
                .borrow(),
            self.pane,
            bytes,
        );
    }

    /// Drains the bytes the pane parser queued to its real stream.
    pub(crate) fn replies(&self) -> Vec<u8> {
        let server = self
            .fixture()
            .borrow();
        let mux = server.mux();
        let pty = mux
            .with_pane_process(self.pane, |record| {
                record
                    .io()
                    .pty()
                    .unwrap()
            })
            .unwrap();
        let peer = &mut *self
            .reply_peer
            .borrow_mut();
        drain_pty(&self.reply_runtime, mux.streams(), pty, peer)
    }

    /// Flushes the client's output and returns its cumulative transcript, as in the root fixture.
    pub(crate) fn tty_bytes(&self, index: usize) -> Vec<u8> {
        let written = client_tty::tty_bytes(
            self.fixture()
                .borrow()
                .clients(),
            self.clients[index],
        );
        let mut transcripts = self
            .transcripts
            .borrow_mut();
        transcripts[index].extend_from_slice(&written);
        transcripts[index].clone()
    }
}

impl Drop for PaneFixture {
    fn drop(&mut self) {
        release_pane_scene(
            self.fixture()
                .borrow(),
            self.pane,
            &self.clients,
        );
    }
}

/// The root `ScreenOptions` over a fresh server fixture, without the root's process-wide message lock.
pub(crate) struct ScreenOptions {
    fixture: ServerFixture,
}

impl ScreenOptions {
    /// Installs the root fixture's message-limit default and value, then the extended-keys default.
    pub(crate) fn install() -> Self {
        Self::with_sinks(&event_dispatch::SINKS)
    }

    fn with_sinks(sinks: &'static SinkExecutor) -> Self {
        let fixture = ServerFixture::with_sinks(sinks);
        let globals = fixture
            .borrow()
            .mux()
            .globals();
        let global_options = globals.global_options();
        let definition = OptionDef::find(b"message-limit").expect("message-limit is a known option");
        global_options
            .borrow_mut()
            .set_default(definition, None);
        global_options
            .borrow_mut()
            .set_number(b"message-limit", 1000);
        let definition = OptionDef::find(b"extended-keys").expect("extended-keys is a known option");
        global_options
            .borrow_mut()
            .set_default(definition, None);
        Self {
            fixture,
        }
    }

    /// The server fixture that replaces the root fixture's `core()`.
    pub(crate) fn fixture(&self) -> &ServerFixture {
        &self.fixture
    }
}

/// Writes observer inputs or results into this root's real user-option store, not process-global state.
pub(crate) fn set_observer_value(server: ServerBorrow<'_>, name: &[u8], value: &[u8]) {
    server
        .mux()
        .globals()
        .global_options()
        .borrow_mut()
        .set_string(name, value, false);
}

/// Reads an observer value; an unset value is empty, as an initially empty observation log is.
pub(crate) fn observer_value(server: ServerBorrow<'_>, name: &[u8]) -> Vec<u8> {
    let options = server
        .mux()
        .globals()
        .global_options()
        .borrow();
    options
        .get_only(name)
        .map(|entry| {
            entry
                .required_string(name)
                .to_vec()
        })
        .unwrap_or_default()
}

/// Appends one observation as named user options, preserving raw field bytes and dispatch order.
pub(crate) fn record_observation(server: ServerBorrow<'_>, values: &BTreeMap<Vec<u8>, Vec<u8>>) {
    let count = observations(server).len();
    for (name, value) in values {
        let mut key = format!("@trace-{count}-").into_bytes();
        key.extend_from_slice(name);
        set_observer_value(server, &key, value);
    }
}

/// Snapshots the public payload while it is being dispatched, before later effects change live objects.
pub(crate) fn record_notification(server: ServerBorrow<'_>, notification: &Notification) {
    let values = notification
        .data()
        .public_fields()
        .map(|field| {
            (
                field
                    .name()
                    .to_vec(),
                field
                    .render(server.events())
                    .into_owned(),
            )
        })
        .collect();
    record_observation(server, &values);
}

/// Returns the observations stored by this fixture in dispatch order.
pub(crate) fn observations(server: ServerBorrow<'_>) -> Vec<BTreeMap<Vec<u8>, Vec<u8>>> {
    let options = server
        .mux()
        .globals()
        .global_options()
        .borrow();
    let mut records = BTreeMap::<usize, BTreeMap<Vec<u8>, Vec<u8>>>::new();
    for entry in options.entries() {
        let Some(rest) = entry
            .name()
            .strip_prefix(b"@trace-")
        else {
            continue;
        };
        let separator = rest
            .iter()
            .position(|byte| *byte == b'-')
            .unwrap();
        let index = str::from_utf8(&rest[..separator])
            .unwrap()
            .parse()
            .unwrap();
        records
            .entry(index)
            .or_default()
            .insert(
                rest[separator + 1..].to_vec(),
                entry
                    .required_string(entry.name())
                    .to_vec(),
            );
    }
    records
        .into_values()
        .collect()
}

/// Appends a simple dispatch tag without giving a recipient a captured callback.
pub(crate) fn record_tag(server: ServerBorrow<'_>, tag: &[u8]) {
    record_observation(server, &BTreeMap::from([(b"tag".to_vec(), tag.to_vec())]));
}

/// Reads the simple tags recorded at dispatch points.
pub(crate) fn tags(server: ServerBorrow<'_>) -> Vec<Vec<u8>> {
    observations(server)
        .into_iter()
        .map(|mut record| {
            record
                .remove(b"tag".as_slice())
                .unwrap()
        })
        .collect()
}

/// Registers an identifiable observer using a real queue allocation and wait registration.
pub(crate) fn add_tagged_sink(
    server: ServerBorrow<'_>,
    name: &[u8],
    tag: &[u8],
) -> (QueueItemId, model_key::EventSinkKey) {
    use soma_events::event_registry::SinkKind;
    use soma_events::events::Events;
    use soma_queue::continuation::Continuation;
    use soma_queue::queue_item_batch::QueueItemBatch;

    let mut items = QueueItemBatch::continuation(b"observer", Continuation::EmptyCommand).into_inner();
    let item = items
        .pop_front()
        .unwrap();
    let id = item.id();
    item.state()
        .add_format(b"tag", |out| out.bytes(tag));
    server
        .clients()
        .queue()
        .insert_item(item);
    let sink = Events::new(
        server
            .events()
            .dispatch(),
    )
    .add_sink(name, SinkKind::WaitFor(id));
    server
        .wait()
        .with_records_mut(|wait| wait.push_event_waiter(id, sink, BString::from(name), None, false));
    (id, sink)
}

/// Reads the tag carried by an observer's real queue state.
pub(crate) fn sink_tag(server: ServerBorrow<'_>, item: QueueItemId) -> Vec<u8> {
    server
        .clients()
        .queue()
        .with_item(item, |item| {
            item.state()
                .formats()
                .get(b"tag".as_slice())
                .unwrap()
                .to_vec()
        })
}

/// The root `split_window`: sparse pane IDs 3/7, a horizontal split and the left pane active.
pub(crate) fn split_window(server: ServerBorrow<'_>, sx: u32, sy: u32) -> (WindowKey, PaneKey, PaneKey) {
    use soma_mux::layout::layout_tree::{allocate_tiled_split, parse_tiled_split};
    use soma_mux::spawn::flags::SpawnFlags;

    let window_key = window(
        server,
        Size {
            width: sx,
            height: sy,
        },
    );
    Windows::new(server.mux()).retain_window(window_key, b"fixture");
    let [left, right] = [(); 2].map(|_| {
        let discarded =
            [(); 3].map(|_| pane_create::add_pane(server, window_key, None, 0, SpawnFlags::FULLSIZE));
        let pane = pane_create::add_pane(server, window_key, None, 0, SpawnFlags::FULLSIZE);
        for discarded in discarded {
            use soma_mux::window::panes::Panes;

            Windows::new(server.mux()).remove_pane_order(window_key, discarded);
            server_window_lifecycle::destroy_pane(server, discarded);
            let panes = Panes::new(server.mux());
            let _ = panes.take_destroyed_pane_lifecycle(discarded);
            panes.finish_pane_destroy(discarded);
            server_window_lifecycle::reclaim_pane(server, discarded);
        }
        pane
    });
    layout_fix::init(server, window_key, left);
    let split =
        parse_tiled_split(server.mux(), &NoLayoutArguments, window_key, left, SpawnFlags::HORIZONTAL).unwrap();
    let cell = allocate_tiled_split(server.mux(), window_key, left, split).unwrap();
    layout_fix::assign_pane(server, window_key, cell, right, false);
    layout_fix::fix_panes(server, window_key, None);
    server
        .mux()
        .with_registry_mut(|registry| {
            registry
                .window_mut(window_key)
                .unwrap()
                .set_active(Some(left));
        });
    (window_key, left, right)
}

/// The root `add_float`: a floating leaf above `after`, raised over a zoomed pane.
pub(crate) fn add_float(server: ServerBorrow<'_>, window: WindowKey, after: PaneKey) -> PaneKey {
    let pane = pane_create::add_pane(server, window, Some(after), 0, Default::default());
    let cell = server
        .mux()
        .with_registry_mut(|registry| {
            layout_floating_pane(
                registry
                    .window_mut(window)
                    .unwrap(),
                None,
                LayoutGeometry {
                    sx: 18,
                    sy: 6,
                    xoff: 4,
                    yoff: 2,
                },
            )
        });
    layout_fix::assign_pane(server, window, cell, pane, false);
    server
        .mux()
        .with_registry_mut(|registry| {
            registry
                .pane_mut(pane)
                .unwrap()
                .insert_flags(PaneFlags::FLOATOVERZOOM);
            registry
                .window_mut(window)
                .unwrap()
                .move_pane_in_z_order(pane, 0);
        });
    pane
}

/// A server-created 80×24 window with one pane and its production companions.
pub(crate) fn window_with_pane(server: ServerBorrow<'_>) -> (WindowKey, PaneKey) {
    let mux = server.mux();
    let globals = mux.globals();
    install_non_command_defaults(globals);
    let window = server_window_lifecycle::create_window(server, 80, 24, 0, 0);
    let pane = pane_create::add_pane(server, window, None, 0, Default::default());
    layout_fix::init(server, window, pane);
    (window, pane)
}

struct NoLayoutArguments;

impl LayoutArguments for NoLayoutArguments {
    fn has_flag(&self, _: u8) -> bool {
        false
    }
    fn percentage(&self, _: u8, _: i64, _: i64, _: i64) -> Result<i64, NumberRefusal> {
        unreachable!("the fixture has no size flag")
    }
    fn number(&self, _: u8, _: i64, _: i64) -> Result<i64, NumberRefusal> {
        unreachable!("the fixture has no size flag")
    }
}

/// The root `client_tty` fixtures over server inputs, with the same shared terminal transport registration.
pub(crate) mod client_tty {
    use std::fs::File;
    use std::io::{self, Read};
    use std::os::unix::net::UnixStream;
    use std::rc::Rc;
    use std::time::Duration;

    use soma_client::client_borrow::ClientBorrow;
    use soma_client::client_flags::ClientFlags;
    use soma_id::model_key::ClientKey;
    use soma_runtime::flow::data_entry_receiver::data_entry;
    use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
    use soma_runtime::flow::transport_progress::TransportProgress;
    use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
    use soma_test_harness::local_runtime::run_local;
    use soma_tty::client_terminal::ClientTerminal;
    use soma_tty::client_tty::tty::Tty;
    use soma_tty::client_tty::tty_driver::{TtyDriver, TtyTransport};
    use soma_tty::driver::tty_transport::{tty_event_channel, tty_output_channel};
    use soma_tty::tty_timer::TtyTimerOwner;
    use tokio::sync::watch;
    use tokio::{task, time};

    use crate::test_fixtures::{ServerFixture, register_client};

    /// The root `client_tty::Fixture`, with a server fixture replacing the root owner.
    pub(crate) struct Fixture {
        fixture: ServerFixture,
        terminal: ClientTerminal,
        client: ClientKey,
        _resources: IoResources,
    }

    impl Fixture {
        /// Builds the root fixture's registered client and standalone terminal on a fresh server fixture.
        pub(crate) fn new() -> Self {
            let fixture = ServerFixture::new();
            let key = register_client(fixture.borrow(), b"tty-deadline-test", ClientFlags::empty(), None);
            let mut resources = IoResources::default();
            let descriptor = File::open("/dev/null").unwrap();
            let resource = resources
                .try_register(UnregisteredResource::fd(descriptor.into()))
                .unwrap();
            let source = resources
                .source(resource)
                .unwrap();
            let mut terminal = ClientTerminal::new();
            let clients = fixture
                .borrow()
                .clients();
            terminal
                .tty_mut()
                .set_client_identity(clients.root(), key);
            let progress = Rc::new(TransportProgress::default());
            terminal
                .tty_mut()
                .native_mut()
                .register(source, Rc::clone(&progress));
            clients.with_clients_mut(|clients| {
                clients
                    .client_mut(key)
                    .unwrap()
                    .tty_mut()
                    .native_mut()
                    .register(source, progress);
            });
            Self {
                fixture,
                terminal,
                client: key,
                _resources: resources,
            }
        }

        /// The server fixture that replaces the root fixture's `core()`.
        pub(crate) fn fixture(&self) -> &ServerFixture {
            &self.fixture
        }

        /// The registered client identity, as in the root fixture.
        pub(crate) fn client_key(&self) -> ClientKey {
            self.client
        }

        /// Lends registered terminal fields for setup and assertions, as in the root fixture.
        pub(crate) fn with_registered_tty<R>(&self, use_tty: impl FnOnce(&mut Tty) -> R) -> R {
            self.fixture
                .borrow()
                .clients()
                .with_clients_mut(|clients| {
                    use_tty(
                        clients
                            .client_mut(self.client)
                            .unwrap()
                            .tty_mut(),
                    )
                })
        }

        /// The terminal deadline owner, as in the root fixture.
        pub(crate) fn owner(&self) -> TtyTimerOwner {
            self.terminal
                .tty()
                .native()
                .deadline_owner()
                .expect("test TTY has no resource epoch")
        }
    }

    impl Default for Fixture {
        fn default() -> Self {
            Self::new()
        }
    }

    /// The root `client_tty::tty_bytes`: flushes queued output outside the registry borrow.
    pub(crate) fn tty_bytes(clients: ClientBorrow<'_>, key: ClientKey) -> Vec<u8> {
        let with_tty = |submit: &mut dyn FnMut(&mut Tty)| {
            clients.with_clients_mut(|clients| {
                let client = clients
                    .client_mut(key)
                    .expect("TTY output client");
                submit(client.tty_mut())
            });
        };
        let mut length = 0;
        with_tty(&mut |tty| length = tty.output_len());
        if length == 0 {
            return Vec::new();
        }
        run_local(|| async {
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
            with_tty(&mut |tty| {
                TtyDriver::commit_start(
                    tty,
                    clients.tty_timers(),
                    source,
                    sender.clone(),
                    Rc::clone(&progress),
                    cancel.clone(),
                    false,
                );
                tty.submit_output();
            });
            let transport = TtyTransport::new(
                source,
                lease,
                receiver,
                events,
                cancelled,
                progress,
                ResourceFlowProducer::new(source, data),
            );
            let task = task::spawn_local(transport.run());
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

/// The root `formats::tree`: a targetless tree over the server's live presentation inputs.
pub(crate) fn format_tree(server: ServerBorrow<'_>) -> Box<FormatTree<'_>> {
    FormatTree::new_no_jobs(server.formats(), None, None, FormatTag::None, FormatFlags::empty())
}

/// The root `clients::session`: a named registered session with status and locking disabled.
pub(crate) fn session(server: ServerBorrow<'_>, name: &[u8]) -> SessionKey {
    let mut options = Box::new(options::option_store::OptionStore::new(Some(OptionScope::SESSION)));
    options.set_number(b"status", 0);
    options.set_number(b"lock-after-time", 0);
    let key = session_lifecycle::create_session(
        server,
        SessionInit {
            prefix: None,
            name: Some(name),
            cwd: None,
            environment: Box::default(),
            options,
            termios: None,
        },
    );
    Sessions::new(server.mux()).unpin(key, b"fixture");
    key
}

/// Releases an unpinned session's deadline and reclaims its production storage.
pub(crate) fn release_session(mux: MuxBorrow<'_>, key: SessionKey) {
    mux.timers()
        .remove_owner(MuxTimerOwner::Session(key));
    drop(Sessions::new(mux).take_reclaimable_session(key));
}

/// The root `RegisteredSession` over an owned server fixture, with the same release on drop.
pub(crate) struct RegisteredSession {
    fixture: ServerFixture,
    session_key: SessionKey,
}

impl RegisteredSession {
    /// Registers the root fixture's session with `attached` clients on a fresh server fixture.
    pub(crate) fn new(attached: u32) -> Self {
        let fixture = ServerFixture::new();
        let key = session(fixture.borrow(), b"");
        fixture
            .borrow()
            .mux()
            .with_registry_mut(|registry| {
                let session = registry
                    .session_mut(key)
                    .unwrap();
                for _ in 0..attached {
                    session.note_attached_client();
                }
            });
        Self {
            fixture,
            session_key: key,
        }
    }

    /// The server fixture that replaces the root fixture's `core()`.
    pub(crate) fn fixture(&self) -> &ServerFixture {
        &self.fixture
    }

    /// The registered session identity, as in the root fixture.
    pub(crate) fn key(&self) -> SessionKey {
        self.session_key
    }
}

impl Drop for RegisteredSession {
    fn drop(&mut self) {
        release_session(
            self.fixture
                .borrow()
                .mux(),
            self.session_key,
        );
    }
}

/// The terminal-reply-only form of the root `terminal_input_next`, without command-layer key dispatch.
pub(crate) fn terminal_input_next(server: ServerBorrow<'_>, client: ClientKey) -> bool {
    let Some(step) = server.with_terminal_input(client, |input| input.prepare()) else {
        return false;
    };
    let (event, drain) = step.into_parts();
    assert!(
        event.is_none(),
        "server fixtures feed terminal replies, not keys: key dispatch is the command layer's"
    );
    server.with_terminal_input(client, |input| input.finish(drain));
    true
}

/// The command-layer root `window` fixture: a registered window with non-command option defaults installed.
pub(crate) fn window(server: ServerBorrow<'_>, size: Size) -> WindowKey {
    install_non_command_defaults(
        server
            .mux()
            .globals(),
    );
    server_window_lifecycle::create_window(server, size.width, size.height, 0, 0)
}

/// The command-layer root `link_window`: three indexed panes, first active and second remembered as last.
pub(crate) fn link_window(
    server: ServerBorrow<'_>,
    session: SessionKey,
    index: i32,
    name: &[u8],
) -> model_key::WinLinkKey {
    let window = window(
        server,
        Size {
            width: 80,
            height: 24,
        },
    );
    let mut previous = None;
    for _ in 0..3 {
        previous = Some(pane_create::add_pane(server, window, previous, 0, Default::default()));
    }
    server
        .mux()
        .with_registry_mut(|registry| {
            let state = registry
                .window_mut(window)
                .unwrap();
            state.rename(BString::from(name));
            state
                .options_mut()
                .set_number(b"pane-base-index", 1);
            state
                .options_mut()
                .set_number(b"pane-border-status", 0);
            let first = state.panes()[0];
            state.set_active(Some(first));
        });
    let [first, second] = server
        .mux()
        .with_registry(|registry| {
            let panes = registry
                .window(window)
                .unwrap()
                .panes();
            [panes[0], panes[1]]
        });
    use crate::pane_selection;
    pane_selection::set_active_pane(server, window, second, false);
    pane_selection::set_active_pane(server, window, first, false);
    let link = session_links::attach(server, session, window, index).unwrap();
    server
        .mux()
        .with_registry_mut(|registry| {
            let owner = registry
                .session_mut(session)
                .unwrap();
            if owner
                .current_key()
                .is_none()
            {
                owner.set_current_key(Some(link));
            }
        });
    link
}

/// Installs schema defaults without invoking the command parser under an option-store borrow.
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

/// Admits a real client and initializes its view, then leaves only the requested scene state.
pub(crate) fn register_client(
    server: ServerBorrow<'_>,
    name: &[u8],
    flags: ClientFlags,
    session: Option<SessionKey>,
) -> ClientKey {
    use soma_client::client_messages::ClientIdentify;
    use soma_runtime::runtime_startup;
    use tokio::runtime::Handle;

    let runtime = if Handle::try_current().is_ok() {
        None
    } else {
        Some(runtime_startup::build_current_thread().unwrap())
    };
    let entered = runtime
        .as_ref()
        .map(|runtime| runtime.enter());
    let mut io = ServerIoFixture::new();
    let (socket, _peer) = UnixStream::pair().unwrap();
    let key = {
        let (mut io, peers) = io.io_context_and_peers();
        lifecycle::create_client_from_fd(server.clients(), socket.into(), peers, io.process_io())
    };
    client_lifecycle::initialize_view(server, key);
    let identify = ClientIdentify::new(server.clients(), key);
    identify.ttyname(name);
    identify.finish();
    let view = ClientView::new(server.clients(), key);
    view.close_loss_peer();
    view.update(|client| {
        if let Some(table) = client.clear_key_table() {
            table.release();
        }
        client.apply_flags(flags, ClientFlags::all() & !flags);
    });
    server
        .clients()
        .with_registry_and_clients_mut(|models, clients| {
            clients
                .client_mut(key)
                .unwrap()
                .set_session(session.map(|key| {
                    models
                        .session(key)
                        .unwrap()
                }));
        });
    drop(entered);
    if let Some(runtime) = runtime {
        runtime.shutdown_background();
    }
    key
}

/// Loads a minimal term through real discovery, then removes its mandatory discovery capabilities.
pub(crate) fn empty_term(state: &TtyState, name: &[u8]) -> Box<TermCaps> {
    use soma_tty::client_terminal::ClientTerminal;
    use soma_tty::term::{TermDiscoveryInput, tty_term_create};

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

/// Opens a real runtime stream in the fixture's pane resource table.
pub(crate) fn open_pty(streams: &PaneStreamState, descriptor: OwnedFd) -> Handle<Pty> {
    let stream = PtyStream::new(descriptor).unwrap();
    streams
        .io()
        .open::<Pty>(Box::new(stream))
}

/// Polls the production pump until every queued reply has reached the stream.
pub(crate) async fn flush_pty(streams: &PaneStreamState, pty: Ref<Pty>) {
    use std::future::Future;
    use std::pin::pin;
    use std::task::Poll;

    // The fixture and this pump share the same table for the duration of the flush.
    let mut pumping = pin!(
        streams
            .io()
            .port(pty)
            .pump()
    );
    poll_fn(|cx| {
        assert!(
            pumping
                .as_mut()
                .poll(cx)
                .is_pending(),
            "reply pump stopped before flushing"
        );
        if streams
            .io()
            .port(pty)
            .pending_write()
            == 0
        {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
}

/// Drives the reply reactor separately so synchronous parser tests can flush their non-Send pump in place.
fn drain_pty(runtime: &Runtime, streams: &PaneStreamState, pty: Ref<Pty>, peer: &mut File) -> Vec<u8> {
    use std::future::Future;
    use std::pin::pin;
    use std::task::{Context, Waker};

    let length = streams
        .io()
        .port(pty)
        .pending_write();
    if length == 0 {
        return Vec::new();
    }
    terminal_modes::set_nonblocking(peer.as_fd(), true).unwrap();
    thread::scope(|scope| {
        let (stop, stopped) = oneshot::channel();
        let driver = scope.spawn(move || {
            runtime.block_on(async {
                let _ = time::timeout(Duration::from_secs(2), stopped).await;
            });
        });
        let deadline = StdInstant::now() + Duration::from_secs(2);
        let mut bytes = Vec::new();
        let mut flushing = pin!(flush_pty(streams, pty));
        let mut cx = Context::from_waker(Waker::noop());
        let mut flushed = false;
        while !flushed || bytes.len() < length {
            assert!(StdInstant::now() < deadline, "pane reply drain timed out");
            if !flushed {
                flushed = flushing
                    .as_mut()
                    .poll(&mut cx)
                    .is_ready();
            }
            let mut buffer = [0; 4096];
            match peer.read(&mut buffer) {
                Ok(0) => panic!("pane reply socket closed before draining"),
                Ok(count) => bytes.extend_from_slice(&buffer[..count]),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => thread::yield_now(),
                Err(error) => panic!("pane reply read failed: {error}"),
            }
        }
        let _ = stop.send(());
        driver
            .join()
            .unwrap();
        bytes
    })
}

/// A raw slave preserves query bytes while its master also supports production resize ioctls.
fn raw_reply_peer(slave: OwnedFd) -> File {
    use rustix::termios::{self, OptionalActions};

    let mut settings = termios::tcgetattr(&slave).unwrap();
    settings.make_raw();
    termios::tcsetattr(&slave, OptionalActions::Now, &settings).unwrap();
    File::from(slave)
}
