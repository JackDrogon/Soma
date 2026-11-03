use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::future::Future;
use std::num::NonZeroU64;
use std::os::fd;
use std::os::unix::net::UnixStream;
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Waker};
use std::time::Instant;
use std::{fs, io, str};

use bstr::BString;
use jiff::Timestamp;
use soma_buffer::paste_store::BufferState;
use soma_cell::geometry::Size;
use soma_client::client_borrow::{ClientBorrow, ClientBorrowInit};
use soma_client::client_flags::ClientFlags;
use soma_client::client_state::ClientState;
use soma_client::client_view::ClientView;
use soma_client::file::client_file_owners::ClientFileOwners;
use soma_client::lifecycle;
use soma_command::command_borrow::{CommandBorrow, CommandBorrowInit};
use soma_command::configuration::startup::start_cfg;
use soma_command::pending::file_operation;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::command_state::CommandState;
use soma_command::queue::executor::{CmdResult, Executor};
use soma_command::queue::queues::cmdq_next;
use soma_command::target::find_state::FindState;
use soma_config::config_globals::ConfigGlobals;
use soma_config::config_state::ConfigState;
use soma_config::key_bindings::key_bindings::KeyBindings;
use soma_config::options::option_def::OptionDef;
use soma_config::options::option_owner::OptionOwner;
use soma_config::options::option_store::OptionStore;
use soma_config::options::schema::OptionScope;
use soma_config::options::table::OPTIONS_TABLE;
use soma_control::control_borrow;
use soma_control::control_store::ControlStore;
use soma_emulator::emulator_state::EmulatorState;
use soma_emulator::pane_screen_store::PaneScreenStore;
use soma_emulator::style_links::StyleHyperlinkStore;
use soma_error::error::NumberRefusal;
use soma_events::event_dispatch_state::EventDispatchState;
use soma_events::event_monitor_state::EventMonitorState;
use soma_events::events_borrow;
use soma_events::hooks::hook_monitor_registry::HookMonitorRegistry;
use soma_events::monitor::monitor_borrow::MonitorBorrow;
use soma_format::format_borrow;
use soma_format::format_start_state::FormatStartState;
use soma_format::jobs::format_job_store::FormatJobStore;
use soma_grid::hyperlinks::HyperlinkStore;
use soma_id::model_key::{ClientKey, PaneKey, SessionKey, WinLinkKey, WindowKey};
use soma_id::queue_item::QueueFlow;
use soma_id::resolved_target::ResolvedTarget;
use soma_id::root_id;
use soma_job::job_registry::JobRegistry;
use soma_job::job_requests::JobRequests;
use soma_language::arg_string::ArgString;
use soma_language::arg_value::ArgValue;
use soma_language::catalogue::registration;
use soma_language::cmd_list::CmdList;
use soma_language::command::Command;
use soma_log::text_diagnostics::LoggedCharacterTable;
use soma_mux::deferred_free::DeferredFreeQueue;
use soma_mux::layout::layout_arguments::LayoutArguments;
use soma_mux::model_registry::ModelRegistry;
use soma_mux::mux_state::MuxState;
use soma_mux::options::option_view::OptionView;
use soma_mux::session::session::SessionTime;
use soma_mux::session::sessions::{SessionInit, Sessions};
use soma_mux::{deferred_free, emulator_settings, mux_borrow};
use soma_pane_io::pane_streams::PaneStreamState;
use soma_pane_process::pane_processes::PaneProcessState;
use soma_platform::account::HomeDirectory;
use soma_queue::continuation::Continuation;
use soma_queue::queue_item::{QueueItem, QueueItemKind};
use soma_queue::queue_item_batch::{QueueItemBatch, cmdq_get_command};
use soma_queue::queue_state::QueueState;
use soma_queue::queue_store::QueueStore;
use soma_queue::wait_state::WaitState;
use soma_resource::handle::Ref;
use soma_resource::io::Io;
use soma_resource::kind::{ByteStream, Fd, Pty};
use soma_resource::port::Port;
use soma_runtime::fd::ReactorOpener;
use soma_runtime::stream::fd_stream::FdStream;
use soma_server::event_dispatch::SinkExecutor;
use soma_server::server_borrow::ServerBorrow;
use soma_server::server_io::ServerIo;
use soma_server::server_state::ServerState;
use soma_server::{
    client_lifecycle, event_dispatch, pane_create, pane_selection, session_links, window_lifecycle,
};
use soma_test_harness::local_runtime as time;
use soma_text::width::width_table::WidthTable;
use soma_time::time_locale::TimeLocale;
use soma_timer::deadlines::DispatchOrders;
use soma_timer::turn_time::TurnTime;
use soma_tmux_transport::peers::Peers;
use soma_tty::tty_state::TtyState;
use soma_turn::deferred_frees::DeferredFrees;
use soma_turn::pending_work::PendingWork;
use soma_turn::scheduler::{Phase, Scheduler};
use soma_turn::turn_clock;
use soma_ui::client_view_store::ClientViewStore;
use soma_ui::pane_ui_state::PaneUiState;
use soma_ui::prompt::history::PromptHistory;
use soma_ui::status::message_log::MessageLog;
use soma_ui::ui_borrow;
use soma_ui::ui_timer::UiTimerTable;
use soma_ui::window_ui_state::WindowUiState;

/// Owns one control client's capture socket, the output stream that writes into it, and the complete lines already
/// drained from it.
struct ControlCapture {
    peer: UnixStream,
    output: Port<Fd>,
    lines: Vec<Vec<u8>>,
}

impl ControlCapture {
    /// Writes everything queued on the output, as the role's I/O loop does between turns.
    fn flush(&self) {
        let mut io_loop = pin!(
            self.output
                .clone()
                .io_loop()
        );
        let mut context = Context::from_waker(Waker::noop());
        while self
            .output
            .pending_write()
            != 0
        {
            assert!(
                io_loop
                    .as_mut()
                    .poll(&mut context)
                    .is_pending(),
                "control capture failed"
            );
        }
    }
}

/// Owns the production stores in the role root's destruction order, without lower-layer fixtures.
pub(crate) struct CommandFixture {
    hook_monitors: HookMonitorRegistry,
    window_ui: WindowUiState,
    process: PaneProcessState,
    streams: PaneStreamState,
    mux: MuxState,
    screens: PaneScreenStore,
    pane_ui: PaneUiState,
    controls: ControlStore,
    clients: ClientState,
    client_views: ClientViewStore,
    monitors: EventMonitorState,
    file_operations: file_operation::FileOperations,
    files: ClientFileOwners,
    format_jobs: FormatJobStore,
    ranks: DispatchOrders,
    emulator: EmulatorState,
    deferred_free: DeferredFrees<deferred_free::DeferredFree>,
    format_start: FormatStartState,
    job_requests: JobRequests,
    pending_work: PendingWork,
    next_mode_instance: Cell<u64>,
    ui_timers: UiTimerTable,
    server: ServerState,
    turn_clock: turn_clock::TurnClock,
    turn_time: TurnTime,
    config_globals: ConfigGlobals,
    start_time: Cell<Timestamp>,
    socket_path: RefCell<BString>,
    home: HomeDirectory,
    buffers: BufferState,
    config: ConfigState,
    key_bindings: KeyBindings,
    tty: TtyState,
    event_dispatch: EventDispatchState,
    wait_for: WaitState,
    widths: Rc<WidthTable>,
    characters: Rc<LoggedCharacterTable>,
    style_hyperlinks: StyleHyperlinkStore,
    hyperlink_store: Rc<RefCell<HyperlinkStore>>,
    queue_store: QueueStore,
    command_state: CommandState,
    message_log: MessageLog,
    prompt_history: PromptHistory,
    // Capture sockets carry no domain owners and outlive the stores whose output they collect.
    control_output: RefCell<BTreeMap<ClientKey, ControlCapture>>,
    executor: &'static Executor,
    sinks: &'static SinkExecutor,
}

impl DeferredFreeQueue for CommandFixture {
    fn defer_free(&self, deferred: deferred_free::DeferredFree) {
        self.deferred_free
            .push(deferred, &self.pending_work);
    }
}

impl CommandFixture {
    /// Fresh stores without option defaults, as an empty role root starts them, running the default mock table.
    pub(crate) fn new() -> Self {
        Self::with_executor(&mock::EXECUTOR)
    }

    /// Fresh stores whose queue runs commands, continuations and file events through `executor`.
    pub(crate) fn with_executor(executor: &'static Executor) -> Self {
        Self::with_tables(executor, &event_dispatch::SINKS)
    }

    /// Fresh stores with both injected tables: `executor` for the queue, `sinks` for event recipients.
    pub(crate) fn with_tables(executor: &'static Executor, sinks: &'static SinkExecutor) -> Self {
        let widths = Rc::new(WidthTable::default());
        let hyperlink_store = Rc::new(RefCell::new(HyperlinkStore::new(Rc::clone(&widths))));
        Self {
            hook_monitors: HookMonitorRegistry::default(),
            window_ui: WindowUiState::new(),
            process: PaneProcessState::new(),
            streams: PaneStreamState::new(Rc::new(Io::new(&ReactorOpener))),
            mux: MuxState::new(),
            screens: PaneScreenStore::default(),
            pane_ui: PaneUiState::new(),
            controls: ControlStore::new(),
            clients: ClientState::new(),
            client_views: ClientViewStore::new(),
            monitors: EventMonitorState::new(),
            file_operations: Default::default(),
            files: ClientFileOwners::new(),
            format_jobs: FormatJobStore::new(),
            ranks: DispatchOrders::default(),
            emulator: EmulatorState::new(emulator_settings::default_emulator_settings()),
            deferred_free: DeferredFrees::default(),
            format_start: FormatStartState::new(),
            job_requests: JobRequests::new(),
            pending_work: PendingWork::default(),
            next_mode_instance: Cell::new(1),
            ui_timers: UiTimerTable::default(),
            server: ServerState::new(),
            turn_clock: turn_clock::TurnClock::default(),
            turn_time: TurnTime::new(Instant::now()),
            config_globals: ConfigGlobals::new(),
            start_time: Cell::new(Timestamp::UNIX_EPOCH),
            socket_path: RefCell::default(),
            home: HomeDirectory::default(),
            buffers: BufferState::default(),
            config: ConfigState::new(),
            key_bindings: KeyBindings::new(),
            tty: TtyState::new(),
            event_dispatch: EventDispatchState::new(),
            wait_for: WaitState::new(),
            style_hyperlinks: StyleHyperlinkStore::with_store(Rc::clone(&hyperlink_store)),
            hyperlink_store,
            widths,
            characters: Rc::new(LoggedCharacterTable::default()),
            queue_store: QueueStore::new(),
            command_state: CommandState::new(),
            message_log: MessageLog::new(),
            prompt_history: PromptHistory::new(),
            control_output: RefCell::default(),
            executor,
            sinks,
        }
    }

    /// The command bundle over this fixture's stores, assembled as the role root assembles it.
    pub(crate) fn borrow(&self) -> CommandBorrow<'_> {
        CommandBorrow::new(CommandBorrowInit {
            server: self.server_borrow(),
            executor: self.executor,
            file_operations: &self.file_operations,
            command_state: &self.command_state,
        })
    }
}

impl Default for CommandFixture {
    fn default() -> Self {
        Self::new()
    }
}

/// The root's test-facing surface over the fixture: command tests were written against the role root, and each
/// accessor here assembles exactly the bundle (or calls exactly the lower store step) the root method does.
impl CommandFixture {
    /// Shares the fixture as the root's `shared_state` shares the root.
    pub(crate) fn shared_state(self: &Rc<Self>) -> Rc<Self> {
        Rc::clone(self)
    }

    /// Assembles the command bundle with this fixture's mock executor and pending-work stores.
    pub(crate) fn command_borrow(&self) -> CommandBorrow<'_> {
        self.borrow()
    }

    /// Borrows the server layer owned below this fixture's command state.
    pub(crate) fn server_borrow(&self) -> ServerBorrow<'_> {
        ServerBorrow::new(self.ui_borrow(), &self.controls, &self.wait_for, &self.server, self.sinks)
    }

    /// Exposes the fixture's live presentation state through its server bundle.
    pub(crate) fn ui_borrow(&self) -> ui_borrow::UiBorrow<'_> {
        ui_borrow::UiBorrow::new(ui_borrow::UiBorrowInit {
            events: self.events_borrow(),
            panes: &self.pane_ui,
            windows: &self.window_ui,
            views: &self.client_views,
            history: &self.prompt_history,
            message_log: &self.message_log,
            emulator: &self.emulator,
            hyperlinks: &self.hyperlink_store,
            next_mode_instance: &self.next_mode_instance,
            timers: &self.ui_timers,
        })
    }

    /// Exposes the fixture's session, window and pane model stores.
    pub(crate) fn mux_borrow(&self) -> mux_borrow::MuxBorrow<'_> {
        mux_borrow::MuxBorrow::new(mux_borrow::MuxBorrowInit {
            mux: &self.mux,
            process: &self.process,
            streams: &self.streams,
            ranks: &self.ranks,
            turn_time: &self.turn_time,
            globals: &self.config_globals,
            screens: &self.screens,
            widths: &self.widths,
            deferred_frees: self,
        })
    }

    /// Exposes the fixture's client and command-queue stores.
    pub(crate) fn client_borrow(&self) -> ClientBorrow<'_> {
        ClientBorrow::new(ClientBorrowInit {
            mux: self.mux_borrow(),
            clients: &self.clients,
            files: &self.files,
            queue: &self.queue_store,
            bindings: &self.key_bindings,
            characters: &self.characters,
            config: &self.config,
            tty: &self.tty,
            pending_work: &self.pending_work,
            clock: &self.turn_clock,
            home: &self.home,
            root: root_id::RootId::from_raw(NonZeroU64::MIN),
        })
    }

    /// Exposes event subscriptions and the lower stores shared by this fixture.
    pub(crate) fn events_borrow(&self) -> events_borrow::EventsBorrow<'_> {
        events_borrow::EventsBorrow::new(self.monitor_borrow(), &self.event_dispatch, &self.hook_monitors)
    }

    /// Borrows format-expansion inputs from this fixture's live server state.
    pub(crate) fn format_borrow(&self) -> format_borrow::FormatBorrow<'_> {
        format_borrow::FormatBorrow::new(format_borrow::FormatBorrowInit {
            clients: self.client_borrow(),
            jobs: &self.format_jobs,
            starts: &self.format_start,
            job_requests: &self.job_requests,
            buffers: &self.buffers,
            time_locale: &TimeLocale::POSIX,
            start_time: &self.start_time,
            socket_path: &self.socket_path,
            style_links: &self.style_hyperlinks,
            presentation: &self.pane_ui,
        })
    }

    /// Borrows this fixture's control-client state and output dependencies.
    pub(crate) fn control_borrow(&self) -> control_borrow::ControlBorrow<'_> {
        control_borrow::ControlBorrow::new(self.events_borrow(), &self.controls)
    }

    /// Borrows the monitor registry through this fixture's event layer.
    pub(crate) fn monitor_borrow(&self) -> MonitorBorrow<'_> {
        MonitorBorrow::new(self.format_borrow(), &self.monitors)
    }

    /// Resolves inherited options against the fixture's current model ownership.
    pub(crate) fn options(&self, owner: OptionOwner) -> OptionView<'_> {
        self.format_borrow()
            .options(owner)
    }

    /// Freezes the eligible deferred-release count, capped by the supplied turn budget.
    pub(crate) fn deferred_free_turn_cutoff(&self, budget: usize) -> usize {
        self.deferred_free
            .turn_cutoff(budget)
    }

    /// Takes one deferred release and consumes one slot of the frozen turn count.
    pub(crate) fn pop_deferred_free(&self, remaining: &mut usize) -> Option<deferred_free::DeferredFree> {
        self.deferred_free
            .pop(remaining)
    }

    /// Closes pending-work admission and wakes the fixture's registered role waiter.
    pub(crate) fn begin_shutdown(&self) {
        self.pending_work
            .begin_shutdown();
    }
}

/// A command-layer role owner, as `CoreOwner` is the root's.
pub(crate) type CommandOwner = Rc<CommandFixture>;

/// A fresh command-layer owner, as `test_core()` gives a fresh role root.
pub(crate) fn test_core() -> CommandOwner {
    Rc::new(CommandFixture::new())
}

/// A root running real handlers, for tests whose observations are command side effects.
pub(crate) fn production_core() -> CommandOwner {
    use crate::table;
    Rc::new(CommandFixture::with_executor(&table::EXECUTOR))
}

/// Installs a socket-backed PTY handle without starting any pane tasks.
pub(crate) fn install_pty(mux: mux_borrow::MuxBorrow<'_>, pane: PaneKey, descriptor: fd::OwnedFd) {
    let streams = mux.streams();
    let stream = FdStream::new(descriptor).expect("fixture PTY stream");
    let handle = streams
        .io()
        .open::<Pty>(Box::new(stream));
    mux.with_pane_process_mut(pane, |record| {
        record
            .io_mut()
            .install_pty(handle, streams.gates());
    })
    .expect("fixture pane process");
}

/// Installs a socket-backed pipe handle with the requested read and write gates.
pub(crate) fn install_pipe(
    mux: mux_borrow::MuxBorrow<'_>,
    pane: PaneKey,
    descriptor: fd::OwnedFd,
    reads: bool,
    writes: bool,
) {
    let stream = FdStream::new(descriptor).expect("fixture pipe stream");
    let handle = mux
        .streams()
        .io()
        .open::<Fd>(Box::new(stream));
    mux.with_pane_process_mut(pane, |record| {
        record
            .io_mut()
            .start_pipe(handle, reads, writes);
    })
    .expect("fixture pane process");
}

/// Polls the ordinary I/O loop until the fixture's queued bytes reach its peer.
pub(crate) async fn flush_stream<K: ByteStream>(io: &Rc<Io>, stream: Ref<K>) {
    use std::future::{self, Future};
    use std::pin::pin;
    use std::task::Poll;
    use std::time::Duration;

    // The fixture and its I/O loop share the resource table, exactly as the role and its tasks do.
    let mut io_loop = pin!(
        io.port(stream)
            .io_loop()
    );
    time::timeout(
        Duration::from_secs(2),
        future::poll_fn(|cx| {
            let finished = io_loop
                .as_mut()
                .poll(cx)
                .is_ready();
            if io
                .port(stream)
                .pending_write()
                == 0
            {
                return Poll::Ready(());
            }
            assert!(!finished, "fixture stream failed with queued output");
            Poll::Pending
        }),
    )
    .await
    .expect("fixture output did not drain");
}

/// Registers a real session with deterministic activity and attachment facts for target selection.
pub(crate) fn indexed_session(
    mux: mux_borrow::MuxBorrow<'_>,
    name: &[u8],
    attached: u32,
    time: i64,
) -> SessionKey {
    let sessions = Sessions::new(mux);
    // Recording activity reads `lock-after-time`; a session-local default keeps the scene independent of whether
    // the test installed global defaults.
    let mut options = OptionStore::new(Some(OptionScope::SESSION));
    options.set_default(OptionDef::find(b"lock-after-time").expect("lock-after-time is a table option"), None);
    let key = sessions.register_session(SessionInit {
        prefix: None,
        name: Some(name),
        cwd: None,
        environment: Box::default(),
        options: Box::new(options),
        termios: None,
    });
    sessions.update_activity(key, Some(SessionTime::from_second(time).unwrap()));
    mux.with_registry_mut(|registry| {
        let session = registry
            .session_mut(key)
            .unwrap();
        for _ in 0..attached {
            session.note_attached_client();
        }
        assert_eq!(registry.index_session(key), None);
    });
    key
}

/// A local runtime for a test body, as the root's `run_role` gives one to a role.
use soma_test_harness::local_runtime::run_local as run_role;

/// Stands in for the role driver of a command test: it holds the owner as the driver holds the root (so the owner
/// drops when this does), and lends the server layer's I/O half. Command tests only borrow I/O views; the driver's
/// turns are the app's, and tests that need them live there.
struct FixtureIo {
    peers: Peers,
    // Jobs drop, cancelling their tasks, before the scheduler that queues them.
    jobs: RefCell<JobRegistry>,
    /// Runs job tasks when a test drives jobs; command tests never run the peer phase.
    scheduler: Scheduler,
    turn_requested: Cell<bool>,
}

impl FixtureIo {
    fn new(io: Rc<Io>) -> Self {
        let scheduler = Scheduler::new(1);
        Self {
            peers: Peers::new(Rc::clone(&io), scheduler.spawner(), Phase::new(0)),
            jobs: RefCell::new(JobRegistry::new(io, scheduler.spawner(), Phase::new(0))),
            scheduler,
            turn_requested: Cell::new(false),
        }
    }

    fn io_context_and_peers(&mut self) -> (ServerIo<'_>, &mut Peers) {
        (ServerIo::new(&self.jobs, &self.turn_requested), &mut self.peers)
    }
}

/// Holds the command owner and the production I/O stores needed by synchronous command tests.
pub(crate) struct IoFixture {
    io: FixtureIo,
    owner: CommandOwner,
}

impl IoFixture {
    /// Takes the owner, as `RoleDriver::start` takes the root. No task is spawned.
    pub(crate) fn start(owner: CommandOwner) -> io::Result<Self> {
        // Jobs and the root share the table that receives reaped children's wait statuses.
        let io = Rc::clone(
            owner
                .mux_borrow()
                .streams()
                .io(),
        );
        Ok(Self {
            io: FixtureIo::new(io),
            owner,
        })
    }

    /// Lends the server I/O view backed by this fixture rather than an application driver.
    pub(crate) fn io_context(&mut self) -> ServerIo<'_> {
        self.io
            .io_context_and_peers()
            .0
    }

    /// Adopts a connected client socket the way the server adopts its starting client.
    pub(crate) fn connect(&mut self, fd: fd::OwnedFd) -> ClientKey {
        let server = self
            .owner
            .server_borrow();
        let (_, peers) = self
            .io
            .io_context_and_peers();
        let key = lifecycle::create_client_from_fd(server.clients(), fd, peers);
        client_lifecycle::initialize_view(server, key);
        key
    }

    /// Whether any format start waits for a turn, as the driver's `has_pending_format_start` reads it.
    pub(crate) fn has_pending_format_start(&self) -> bool {
        self.owner
            .format_borrow()
            .starts()
            .has_pending()
    }

    /// Runs real job streams and reaps children in an isolated test process, preserving owner dispatch.
    pub(crate) async fn finish_jobs(&mut self) {
        use std::time::Duration;

        use rustix::io::Errno;
        use rustix::process::{self, WaitOptions};
        use soma_child::wait_status::WaitStatus;
        use soma_command::format_jobs::FormatJobs;

        /// The role's per-turn quota for one phase.
        const JOB_QUANTUM: usize = 64;

        time::timeout(Duration::from_secs(3), async {
            loop {
                let core = Rc::clone(&self.owner);
                let reaped = match process::wait(WaitOptions::NOHANG | WaitOptions::UNTRACED) {
                    // `ECHILD` below means every child is gone, which `reap_child()` does not distinguish.
                    Ok(Some((pid, status))) => {
                        let pid = pid
                            .as_raw_nonzero()
                            .get()
                            .unsigned_abs();
                        let status = WaitStatus::from_raw(status.as_raw());
                        if status.has_ended() {
                            let mux = core.mux_borrow();
                            mux.streams()
                                .io()
                                .complete_wait(pid, status.raw());
                        } else if status
                            .stop_signal()
                            .is_some()
                        {
                            self.io
                                .jobs
                                .borrow()
                                .child_stopped(pid, status);
                        } else {
                            panic!("unexpected job child status: {status:?}");
                        }
                        false
                    }
                    Ok(None) => false,
                    Err(Errno::CHILD) => true,
                    other => panic!("unexpected job child status: {other:?}"),
                };
                // The role's job pass: the job phase runs, then each report is dispatched.
                self.io
                    .scheduler
                    .begin_turn();
                self.io
                    .scheduler
                    .drain(Phase::new(0), JOB_QUANTUM);
                let command = core.command_borrow();
                let io = self.io_context();
                while let Some(report) = io.with_jobs(|jobs| jobs.take_report()) {
                    FormatJobs::new(command).report(&io, report);
                }
                if reaped
                    && self
                        .io
                        .jobs
                        .borrow()
                        .is_empty()
                {
                    break;
                }
                time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .expect("job transports and children settle within the test deadline");
    }

    /// The driver's shutdown: the stand-in spawned no task, so there is nothing to close or join; the I/O half and
    /// the owner are released when the stand-in drops, as the driver releases its root.
    pub(crate) async fn shutdown(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Runs a job scene alone so child reaping cannot consume another test's process.
pub(crate) fn in_job_sandbox(test: &str, scenario: impl FnOnce()) {
    use std::env;

    use soma_test_harness::child_run;
    use soma_test_harness::child_test::ChildTest;

    const CHILD_ENV: &str = "SOMA_COMMAND_JOB_CHILD";
    if env::var(CHILD_ENV).as_deref() == Ok(test) {
        scenario();
        return;
    }
    let root = fs::canonicalize(child_run::new_run_root("command-job")).unwrap();
    let child = ChildTest::new(test)
        .sandboxed()
        .writable(&root);
    let output = child
        .current_dir(&root)
        .env(CHILD_ENV, test)
        .output();
    assert!(
        output
            .status
            .success(),
        "job scenario failed: {output:?}"
    );
}

/// The root helpers command tests used, over the command fixture; each forwards to the same lower step the root's
/// version forwards to.
pub(crate) mod root {
    use std::os::fd;
    use std::os::unix::net::UnixStream;

    use bstr::BString;
    use soma_cell::geometry::Size;
    use soma_client::client_flags::ClientFlags;
    use soma_client::client_view::ClientView;
    use soma_config::options::option_def::OptionDef;
    use soma_emulator::input::parser::input_parser::InputOwner;
    use soma_emulator::input::parser::input_parser_handle::InputParserHandle;
    use soma_emulator::pane_screens::ScreenFlags;
    use soma_id::model_key::{ClientKey, PaneKey, WindowKey};
    use soma_server::{client_lifecycle, layout_fix, pane_input, session_links, terminal_viewport};
    use soma_tty::client_terminal::ClientTerminal;
    use soma_tty::term::{TermDiscoveryInput, tty_term_create};

    use super::{CommandFixture, CommandOwner, IoFixture, pane_create, window_lifecycle};

    /// The fixture's client adoption; `core` must be the owner `driver` was started with.
    pub(crate) fn connect_client(_core: &CommandFixture, driver: &mut IoFixture, fd: fd::OwnedFd) -> ClientKey {
        driver.connect(fd)
    }

    /// Fills missing emulator defaults and runs the server's settings-refresh path.
    pub(crate) fn refresh_settings(core: &CommandFixture) {
        use soma_config::options::option_effects::OptionEffects;
        use soma_config::options::option_owner::OptionOwner;
        use soma_config::options::schema::OptionScope;
        use soma_config::options::table::OPTIONS_TABLE;
        use soma_server::option_changes::OptionChanges;

        let globals = core
            .mux_borrow()
            .globals();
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
                (OptionOwner::Global, globals.global_options())
            } else {
                (OptionOwner::GlobalWindow, globals.global_window_options())
            };
            if core
                .options(owner)
                .with_entry(
                    definition
                        .name
                        .as_bytes(),
                    |entry| entry.is_none(),
                )
            {
                store
                    .borrow_mut()
                    .set_default(definition, None);
            }
        }
        OptionChanges::new(core.server_borrow()).refresh_emulator_settings();
    }

    /// Registers a model pane and its presentation state at the requested cell size.
    pub(crate) fn pane(core: &CommandFixture, size: Size) -> PaneKey {
        let server = core.server_borrow();
        let window = super::window(server, size);
        pane_create::add_pane(server, window, None, 0, Default::default())
    }

    /// Builds a horizontally split window of `sx` by `sy` cells with the left pane active.
    pub(crate) fn split_window(core: &CommandFixture, sx: u32, sy: u32) -> (WindowKey, PaneKey, PaneKey) {
        use soma_mux::layout::layout_tree::{allocate_tiled_split, parse_tiled_split};
        use soma_mux::spawn::flags::SpawnFlags;
        use soma_mux::window::panes::Panes;
        use soma_mux::window::windows::Windows;

        let server = core.server_borrow();
        let mux = core.mux_borrow();
        let window = super::window(
            server,
            Size {
                width: sx,
                height: sy,
            },
        );
        Windows::new(mux).retain_window(window, b"fixture");
        // Keep sparse public pane IDs used by the target-resolution tests, but issue every key through its store.
        let [left, right] = [(); 2].map(|_| {
            let discarded =
                [(); 3].map(|_| pane_create::add_pane(server, window, None, 0, SpawnFlags::FULLSIZE));
            let pane = pane_create::add_pane(server, window, None, 0, SpawnFlags::FULLSIZE);
            for discarded in discarded {
                Windows::new(mux).remove_pane_order(window, discarded);
                let panes = Panes::new(mux);
                panes.detach_destroyed_pane(discarded);
                panes.finish_pane_destroy(discarded);
                window_lifecycle::reclaim_pane(server, discarded);
            }
            pane
        });
        layout_fix::init(server, window, left);
        let split =
            parse_tiled_split(mux, &super::NoLayoutArguments, window, left, SpawnFlags::HORIZONTAL).unwrap();
        let cell = allocate_tiled_split(mux, window, left, split).unwrap();
        layout_fix::assign_pane(server, window, cell, right, false);
        layout_fix::fix_panes(server, window, None);
        mux.with_registry_mut(|registry| {
            registry
                .window_mut(window)
                .unwrap()
                .set_active(Some(left))
        });
        (window, left, right)
    }

    /// The root `PaneFixture` over a command owner: the server layer's pane scene with the root's screen options.
    pub(crate) struct PaneFixture {
        core: CommandOwner,
        pane: PaneKey,
        clients: Vec<ClientKey>,
        /// Keeps the pane stream's peer open so pane writes do not fail on a closed socket.
        _reply_peer: UnixStream,
    }

    impl PaneFixture {
        /// Creates a pane scene with the requested clients, screen defaults and reply capture.
        pub(crate) fn new(client_count: usize) -> Self {
            let core = super::test_core();
            let global_options = core
                .mux_borrow()
                .globals()
                .global_options();
            for name in [b"message-limit".as_slice(), b"extended-keys"] {
                let definition = OptionDef::find(name).expect("known option");
                global_options
                    .borrow_mut()
                    .set_default(definition, None);
            }
            global_options
                .borrow_mut()
                .set_number(b"message-limit", 1000);
            let server = core.server_borrow();
            super::initialize_options(core.mux_borrow());
            core.mux_borrow()
                .globals()
                .global_session_options()
                .borrow_mut()
                .set_number(b"status", 0);
            let window = window_lifecycle::create_window(server, 20, 5, 0, 0);
            let pane = pane_create::add_pane(server, window, None, 0, Default::default());
            layout_fix::init(server, window, pane);
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .unwrap()
                        .set_active(Some(pane))
                });
            let session = clients::session(&core, b"input-fixture");
            let link = session_links::attach(server, session, window, 0).unwrap();
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(link));
                });
            let clients = (0..client_count)
                .map(|_| {
                    let key = clients::register_test_client_with_flags_and_session(
                        &core,
                        b"input-fixture",
                        ClientFlags::TERMINAL,
                        Some(session),
                    );
                    let mut terminal = ClientTerminal::new();
                    let capabilities = [BString::from("clear=clear"), BString::from("cup=cursor")];
                    let mut term = tty_term_create(
                        core.client_borrow()
                            .tty(),
                        &mut terminal,
                        TermDiscoveryInput {
                            client_name: b"fixture",
                            name: b"test",
                            capabilities: &capabilities,
                            colorterm: None,
                            configured_features: Vec::new(),
                            overrides: Vec::new(),
                        },
                    )
                    .term
                    .unwrap();
                    for capability in [
                        b"clear@".as_slice(),
                        b"cup=C%i%p1%d;%p2%d;",
                        b"el=E",
                        b"sgr0=Z",
                        b"setaf=F%p1%d;",
                        b"Sync=S%p1%d;",
                        b"smcup=A",
                        b"rmcup=a",
                    ] {
                        term.apply(capability, false);
                    }
                    core.client_borrow()
                        .with_clients_mut(|clients| {
                            let tty = clients
                                .client_mut(key)
                                .unwrap()
                                .tty_mut();
                            tty.set_size(
                                Size {
                                    width: 20,
                                    height: 5,
                                },
                                tty.cell_pixels(),
                            );
                            tty.install_term(term);
                        });
                    terminal_viewport::update_client(server, key);
                    core.client_borrow()
                        .with_clients_mut(|clients| {
                            clients
                                .client_mut(key)
                                .unwrap()
                                .apply_flags(ClientFlags::empty(), ClientFlags::ALL_REDRAW);
                        });
                    key
                })
                .collect();
            let parser = server.with_input(None, |input| InputParserHandle::new(input, InputOwner::Pane(pane)));
            core.mux_borrow()
                .with_registry_and_screens_mut(|_, screens| {
                    assert!(
                        screens
                            .get_mut(pane)
                            .unwrap()
                            .install_input_parser(parser)
                            .is_none()
                    );
                });
            core.mux_borrow()
                .screens()
                .remove_flags(pane, ScreenFlags::REDRAW);
            let (socket, peer) = UnixStream::pair().unwrap();
            super::install_pty(core.mux_borrow(), pane, socket.into());
            Self {
                core,
                pane,
                clients,
                _reply_peer: peer,
            }
        }

        /// Borrows the shared command owner that keeps this pane scene alive.
        pub(crate) fn core(&self) -> &CommandOwner {
            &self.core
        }

        /// Identifies the scene's pane for direct model or presentation assertions.
        pub(crate) fn pane(&self) -> PaneKey {
            self.pane
        }

        /// Feeds raw pane output through the server's input-parsing path.
        pub(crate) fn parse(&self, bytes: &[u8]) {
            pane_input::parse_buffer(
                self.core
                    .server_borrow(),
                self.pane,
                bytes,
            );
        }
    }

    impl Drop for PaneFixture {
        fn drop(&mut self) {
            let server = self
                .core
                .server_borrow();
            let parser = self
                .core
                .mux_borrow()
                .with_registry_and_screens_mut(|_, screens| {
                    screens
                        .get_mut(self.pane)
                        .unwrap()
                        .take_input_parser()
                });
            if let Some(parser) = parser {
                let owner = parser.owner();
                server.with_input(Some(self.pane), |input| parser.release(input));
                assert!(
                    self.core
                        .ui_borrow()
                        .emulator()
                        .with_input_parser(owner, |_| ())
                        .is_none()
                );
            }
            for &client in &self.clients {
                self.core
                    .client_borrow()
                    .with_clients_mut(|clients| assert!(clients.detach_client(client)));
                ClientView::new(
                    self.core
                        .client_borrow(),
                    client,
                )
                .release();
                client_lifecycle::free_deferred(server, client);
            }
        }
    }

    /// Terminal-output capture over the fixture's registered clients.
    pub(crate) mod client_tty {}

    /// Control-client output-ordering scenes and captured protocol replies.
    pub(crate) mod control {
        use std::os::unix::net::UnixStream;

        use soma_control::control_clients::ControlClients;
        use soma_control::transport::control_stdio::{ControlInput, ControlOutput};
        use soma_id::model_key::ClientKey;
        use soma_resource::kind::Fd;
        use soma_runtime::stream::blocking_fd_stream::BlockingFdStream;

        use crate::test_fixtures::{CommandFixture, ControlCapture};

        /// Registers a control client whose output stream writes into a socket; `replies` writes and reads it back.
        pub(crate) fn queued_client(core: &CommandFixture) -> ClientKey {
            let key = super::clients::register_test_client(core, b"control-ordering");
            let (socket, peer) = UnixStream::pair().unwrap();
            peer.set_nonblocking(true)
                .unwrap();
            let handle = core
                .mux_borrow()
                .streams()
                .io()
                .open::<Fd>(Box::new(BlockingFdStream::new(socket.into())));
            let output = handle
                .port()
                .unwrap();
            ControlClients::new(core.control_borrow())
                .context(key)
                .start(ControlInput::Missing, ControlOutput::Stream(handle));
            core.control_output
                .borrow_mut()
                .insert(
                    key,
                    ControlCapture {
                        peer,
                        output,
                        lines: Vec::new(),
                    },
                );
            key
        }

        /// Snapshots written control reply lines in protocol production order.
        pub(crate) fn replies(core: &CommandFixture, client: ClientKey) -> Vec<Vec<u8>> {
            use std::io::{ErrorKind, Read};

            assert!(
                core.control_borrow()
                    .store()
                    .contains(client),
                "control fixture state"
            );
            let mut captures = core
                .control_output
                .borrow_mut();
            let capture = captures
                .get_mut(&client)
                .expect("control capture socket");
            capture.flush();
            let ControlCapture {
                peer,
                lines,
                ..
            } = capture;
            let mut bytes = Vec::new();
            match peer.read_to_end(&mut bytes) {
                Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                result => panic!("control capture socket closed: {result:?}"),
            }
            if !bytes.is_empty() {
                assert_eq!(bytes.last(), Some(&b'\n'), "control replies end at line boundaries");
                lines.extend(
                    bytes[..bytes.len() - 1]
                        .split(|byte| *byte == b'\n')
                        .map(<[u8]>::to_vec),
                );
            }
            lines.clone()
        }
    }

    /// Client and session registration helpers for command-layer scenes.
    pub(crate) mod clients {
        use soma_client::client_flags::ClientFlags;
        use soma_config::options::option_store::OptionStore;
        use soma_config::options::schema::OptionScope;
        use soma_id::model_key::{ClientKey, SessionKey};
        use soma_mux::session::sessions::{SessionInit, Sessions};
        use soma_server::session_lifecycle;

        use super::CommandFixture;
        use crate::test_fixtures::register_client;

        /// Registers a named, unattached client with empty flags and a presentation record.
        pub(crate) fn register_test_client(core: &CommandFixture, name: &[u8]) -> ClientKey {
            register_client(core, name, ClientFlags::empty(), None)
        }

        /// Registers a client attached to the supplied session with empty flags.
        pub(crate) fn register_test_client_with_session(
            core: &CommandFixture,
            name: &[u8],
            session: SessionKey,
        ) -> ClientKey {
            register_client(core, name, ClientFlags::empty(), Some(session))
        }

        /// Registers a client with explicit flags and an optional attached session.
        pub(crate) fn register_test_client_with_flags_and_session(
            core: &CommandFixture,
            name: &[u8],
            flags: ClientFlags,
            session: Option<SessionKey>,
        ) -> ClientKey {
            register_client(core, name, flags, session)
        }

        /// Allocates the status and message deadline ordering identities normally assigned at creation.
        pub(crate) fn install_status_deadline_orders(core: &CommandFixture, key: ClientKey) {
            let ranks = core
                .mux_borrow()
                .ranks();
            let [status, message, cycle] = [(); 3].map(|_| ranks.next());
            core.ui_borrow()
                .with_client_and_view_mut(key, |client, view| {
                    view.set_status_deadline_order(status);
                    view.set_message_deadline_order(message);
                    client.set_format_cycle_deadline_order(cycle);
                });
        }

        /// Creates a named session with status display and automatic locking disabled.
        pub(crate) fn session(core: &CommandFixture, name: &[u8]) -> SessionKey {
            let mut options = Box::new(OptionStore::new(Some(OptionScope::SESSION)));
            options.set_number(b"status", 0);
            options.set_number(b"lock-after-time", 0);
            let key = session_lifecycle::create_session(
                core.server_borrow(),
                SessionInit {
                    prefix: None,
                    name: Some(name),
                    cwd: None,
                    environment: Box::default(),
                    options,
                    termios: None,
                },
            );
            Sessions::new(core.mux_borrow()).unpin(key, b"fixture");
            key
        }
    }
}

/// Creates an attached session with a current window and active pane for config cause routing.
pub(crate) fn config_cause_target(server: ServerBorrow<'_>, name: &[u8]) -> (SessionKey, PaneKey) {
    let session = Sessions::new(server.mux()).register_session(SessionInit {
        prefix: None,
        name: Some(name),
        cwd: None,
        environment: Box::default(),
        options: Box::new(OptionStore::new(Some(OptionScope::SESSION))),
        termios: None,
    });
    server
        .mux()
        .with_registry_mut(|registry| {
            registry
                .session_mut(session)
                .unwrap()
                .note_attached_client();
            assert_eq!(registry.index_session(session), None);
        });
    let link = link_window(server, session, 0, name);
    let pane = server
        .mux()
        .with_registry(|registry| {
            let target = registry
                .targets()
                .winlink_target(link);
            target
                .pane
                .unwrap()
        });
    (session, pane)
}

/// The default test executor: an immutable table, so behavior is a property of the value the fixture is built
/// with, not of state registered earlier on the thread. Tests that need other behavior declare their own
/// `static` table (or pass the production `table::EXECUTOR`) to `CommandFixture::with_executor`.
pub(crate) mod mock {
    use soma_command::command_borrow::CommandBorrow;
    use soma_command::queue::cmd_ctx::CmdCtx;
    use soma_command::queue::executor::{CmdResult, Executor};
    use soma_id::model_key::ClientKey;
    use soma_id::queue_item::{QueueFlow, QueueItemId};
    use soma_interaction::continuations;
    use soma_interaction::prompt::dispatch;
    use soma_language::command::Command;
    use soma_language::command_id::CommandId;
    use soma_queue::continuation::Continuation;
    use soma_server::server_io::ServerIo;
    use soma_ui::prompt::prompt::PromptResult;
    use soma_ui::prompt::prompt_input::PromptFire;

    use crate::table::registration;

    /// Replaces two command handlers: `kill-server` waits and `wait-for` records into the item's queue state; every
    /// other command, owner continuation and prompt input runs the production dispatch, as in the
    /// server. Tests of the real `kill-server` or `wait-for` use `production_core`.
    pub(crate) static EXECUTOR: Executor =
        Executor::new(command, continuation, prompt_input).with_async(registration::async_command);

    /// The default table's command behavior, reusable by test tables that override other commands.
    pub(crate) fn command(id: CommandId, command: &Command, context: &mut CmdCtx<'_, '_>) -> CmdResult {
        match id {
            // kill-server has no target requirements or entry flags, so it stands in for a waiting command.
            CommandId::KillServer => Ok(QueueFlow::Wait),
            CommandId::WaitFor => super::record_state(command, context),
            _ => handler(id, command, context),
        }
    }

    /// The production handler bound to `id`, for test tables that override some commands.
    pub(crate) fn handler(id: CommandId, command: &Command, context: &mut CmdCtx<'_, '_>) -> CmdResult {
        registration::dispatch(id, command, context)
    }

    /// The production owner-continuation dispatch, for test tables.
    pub(crate) fn continuation(
        command: CommandBorrow<'_>,
        id: QueueItemId,
        work: Continuation,
        io: &mut ServerIo<'_>,
    ) -> CmdResult {
        continuations::dispatch(command, id, work, io)
    }

    /// The production prompt input policy, for test tables.
    pub(crate) fn prompt_input(
        command: CommandBorrow<'_>,
        client: Option<ClientKey>,
        fire: &mut PromptFire,
    ) -> PromptResult {
        dispatch::deliver(command, client, fire)
    }
}

/// Real queue, task and file stores shared by the buffer file command tests.
pub(crate) mod buffer_files {
    use std::ffi::OsStr;
    use std::fs;
    use std::os::unix::ffi::OsStrExt;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::task::{Context, Poll, Waker};

    use soma_client::client_flags::ClientFlags;
    use soma_client::client_view::ClientView;
    use soma_client::file::client_file_registry::FileScope;
    use soma_client::file::client_files::ClientFiles;
    use soma_command::parser::entry;
    use soma_command::pending::file_operation;
    use soma_command::queue::command_tasks::AdmittedTask;
    use soma_command::queue::executor::CommandResult;
    use soma_command::queue::queues::cmdq_next;
    use soma_id::model_key::{ClientFileKey, ClientKey};
    use soma_id::queue_item::QueueItemId;
    use soma_queue::queue_item_batch::cmdq_get_command;
    use soma_queue::queue_owner::QueueOwner;
    use soma_test_harness::child_run;

    use crate::test_fixtures;
    use crate::test_fixtures::root::control;
    use crate::test_fixtures::{CommandFixture, IoFixture};

    /// Owns one driver and isolated files, with control framing and local file I/O enabled initially.
    pub(crate) struct BufferFileScene {
        // The scene and driver share the same role fixture so all stores outlive pending tasks.
        pub(crate) core: Rc<CommandFixture>,
        pub(crate) driver: IoFixture,
        pub(crate) client: ClientKey,
        pub(crate) directory: PathBuf,
    }

    impl BufferFileScene {
        /// Initializes the real async command table and completes the startup queue before each test.
        pub(crate) fn new() -> Self {
            let core = test_fixtures::test_core();
            test_fixtures::initialize_options(core.mux_borrow());
            let client = control::queued_client(&core);
            ClientView::new(core.client_borrow(), client).update(|client| {
                client.apply_flags(ClientFlags::CONTROL | ClientFlags::ATTACHED, ClientFlags::empty());
            });
            let mut driver = IoFixture::start(Rc::clone(&core)).unwrap();
            test_fixtures::finish_loading(core.command_borrow(), &mut driver.io_context());
            Self {
                core,
                driver,
                client,
                directory: child_run::new_run_root("buffer-files-async"),
            }
        }

        /// Writes raw filename and data bytes under this scene's disposable run root.
        pub(crate) fn write(&self, name: &[u8], bytes: &[u8]) -> PathBuf {
            let path = self
                .directory
                .join(OsStr::from_bytes(name));
            fs::write(&path, bytes).unwrap();
            path
        }

        /// Returns the first item, not append's last-item result, for cancellation assertions.
        pub(crate) fn enqueue(&self, text: &[u8]) -> QueueItemId {
            let command = self
                .core
                .command_borrow();
            let list = entry::parse(command, text, None).unwrap();
            command
                .clients()
                .admission()
                .append(Some(self.client), cmdq_get_command(list, None));
            command
                .clients()
                .queue()
                .with_queue(QueueOwner::Client(self.client), |queue| {
                    *queue
                        .items()
                        .front()
                        .unwrap()
                })
        }

        /// Runs the ordinary queue without implicitly servicing its admitted command tasks.
        pub(crate) fn drain(&mut self) -> u32 {
            cmdq_next(
                self.core
                    .command_borrow(),
                Some(self.client),
                &mut self
                    .driver
                    .io_context(),
            )
        }

        /// Takes a real admitted task so the test controls terminal delivery and the subsequent poll.
        pub(crate) fn admitted(&self) -> AdmittedTask {
            self.core
                .command_borrow()
                .command_state()
                .tasks()
                .take_admitted()
                .expect("buffer command waits")
        }

        /// Polls with role borrows exactly as a command session does.
        pub(crate) fn poll(&mut self, task: &mut AdmittedTask) -> Poll<CommandResult> {
            task.task
                .poll_in(
                    self.core
                        .command_borrow(),
                    &mut self
                        .driver
                        .io_context(),
                    &mut Context::from_waker(Waker::noop()),
                )
        }

        /// Applies the ready result through the task store's sole reporting and queue-continuation boundary.
        pub(crate) fn finish(&mut self, mut task: AdmittedTask) {
            let Poll::Ready(result) = self.poll(&mut task) else {
                panic!("file completion has not arrived")
            };
            let command = self
                .core
                .command_borrow();
            command
                .command_state()
                .tasks()
                .finish(
                    command,
                    &mut self
                        .driver
                        .io_context(),
                    task.id,
                    result,
                );
        }

        /// Finds the one pending buffer transfer, excluding persistent control output streams.
        pub(crate) fn file(&self, scope: FileScope) -> ClientFileKey {
            let keys = ClientFiles::new(
                self.core
                    .client_borrow(),
            )
            .keys(scope);
            assert_eq!(keys.len(), 1);
            keys[0]
        }

        /// Delivers one local file's deferred terminal event without running command tasks.
        pub(crate) fn deliver_local(&self) {
            assert!(file_operation::deliver_completion(
                self.core
                    .command_borrow(),
                self.file(FileScope::Role)
            ));
        }

        /// Reads control output after flushing the scene's own queued peer frames.
        pub(crate) fn replies(&self) -> Vec<Vec<u8>> {
            control::replies(&self.core, self.client)
        }

        /// Applies deferred request destruction at the production safe boundary.
        pub(crate) fn apply_releases(&self) {
            let command = self
                .core
                .command_borrow();
            command
                .command_state()
                .apply_releases(command);
        }

        /// Observes the separate selection, file and queue keep-alives.
        pub(crate) fn pins(&self, client: ClientKey) -> usize {
            self.core
                .client_borrow()
                .with_clients(|clients| clients.client_pins(client))
                .unwrap()
        }
    }

    impl Drop for BufferFileScene {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.directory).unwrap();
        }
    }
}

/// Builds a real catalogue command list from argv, without executing it or inventing command metadata.
pub(crate) fn catalogue_list(inputs: ClientBorrow<'_>, words: &[&[u8]]) -> Rc<CmdList> {
    let mut values: Vec<_> = words
        .iter()
        .map(|word| ArgValue::String(ArgString::from(*word)))
        .collect();
    let mut list = CmdList::new(
        inputs
            .queue()
            .list_groups(),
        inputs
            .mux()
            .widths(),
    );
    registration::append_parsed(&mut list, &mut values, None, 0, Default::default()).unwrap();
    Rc::new(list)
}

/// Wraps a catalogue command list in the queue's production batch constructor.
pub(crate) fn catalogue_command(
    clients: ClientBorrow<'_>,
    words: &[&[u8]],
    state: Option<Rc<QueueState>>,
) -> QueueItemBatch {
    cmdq_get_command(catalogue_list(clients, words), state)
}

/// A waiting command with no effects or deferred-completion owner (needs the default `mock::EXECUTOR`).
pub(crate) fn waiting_command(clients: ClientBorrow<'_>) -> QueueItemBatch {
    catalogue_command(clients, &[b"kill-server"], None)
}

/// Counts executions under an argument-selected key in the item's shared queue state.
pub(crate) fn recording_command(clients: ClientBorrow<'_>, state: Rc<QueueState>, key: &[u8]) -> QueueItemBatch {
    catalogue_command(clients, &[b"wait-for", b"-L", key], Some(state))
}

// The default table's wait-for: -L counts runs under the key, otherwise the key is appended to the trace.
fn record_state(command: &Command, context: &mut CmdCtx<'_, '_>) -> CmdResult {
    let key = command
        .args()
        .string(0)
        .expect("test wait-for has a key");
    if command
        .args()
        .flag_count(b'L')
        == 0
    {
        record_trace(context.state(), str::from_utf8(key).expect("trace labels are UTF-8"));
        return Ok(QueueFlow::Normal);
    }
    let runs = recorded_runs(context.state(), key) + 1;
    context
        .state()
        .add_format(key, |value| {
            value.bytes(
                runs.to_string()
                    .as_bytes(),
            )
        });
    Ok(QueueFlow::Normal)
}

/// Reads a recorder's count without retaining a queue-storage borrow.
pub(crate) fn recorded_runs(state: &QueueState, key: &[u8]) -> usize {
    let formats = state.formats();
    match formats.get(key) {
        Some(value) => str::from_utf8(value)
            .unwrap()
            .parse()
            .unwrap(),
        None => 0,
    }
}

/// Records ordered observations from handlers and synchronous event sinks in one shared state.
pub(crate) fn record_trace(state: &QueueState, label: &str) {
    let mut trace = {
        let formats = state.formats();
        formats
            .get(b"queue-test-trace".as_slice())
            .cloned()
            .unwrap_or_default()
    };
    trace.extend_from_slice(label.as_bytes());
    trace.push(b'\n');
    state.add_format(b"queue-test-trace", |value| value.bytes(&trace));
}

/// Returns the trace at the current observation point, without borrowing it across effects.
pub(crate) fn queue_trace(state: &QueueState) -> Vec<String> {
    let formats = state.formats();
    let Some(trace) = formats.get(b"queue-test-trace".as_slice()) else {
        return Vec::new();
    };
    let text = str::from_utf8(trace).unwrap();
    text.lines()
        .map(str::to_owned)
        .collect()
}

/// A catalogue command whose trace label is an argument, not a captured value.
pub(crate) fn tracing_command(clients: ClientBorrow<'_>, state: Rc<QueueState>, label: &str) -> QueueItemBatch {
    catalogue_command(clients, &[b"wait-for", label.as_bytes()], Some(state))
}

/// The production empty-list continuation, retaining neither a command list nor caller state.
pub(crate) fn empty_command(clients: ClientBorrow<'_>) -> QueueItemBatch {
    let list = CmdList::new(
        clients
            .queue()
            .list_groups(),
        clients
            .mux()
            .widths(),
    );
    cmdq_get_command(Rc::new(list), None)
}

/// Runs pending global callbacks before releasing their role root.
pub(crate) fn drain_global_queue(owner: CommandOwner) {
    run_role(|| async move {
        let core = owner.shared_state();
        let mut driver = IoFixture::start(owner).unwrap();
        cmdq_next(core.command_borrow(), None, &mut driver.io_context());
        driver
            .shutdown()
            .await
            .unwrap();
    })
    .unwrap();
}

/// The lookup's target while its model relationships are still live, as the queue samples a current target.
pub(crate) fn live_snapshot(target: &FindState, registry: &ModelRegistry) -> Option<ResolvedTarget> {
    let snapshot = target.snapshot();
    registry
        .target_is_live(&snapshot)
        .then_some(snapshot)
}

/// Releases a command item a test unlinked itself: its client pins go back through the client view, as the
/// queue's own release does. Unrun work that holds an owner would need that owner's cancellation, so it fails the
/// test.
pub(crate) fn release_command_item(command: CommandBorrow<'_>, mut item: Box<QueueItem>) {
    assert!(
        !matches!(item.kind(), QueueItemKind::Continuation(Some(Continuation::Task { .. }))),
        "a test released an item with unrun owner work"
    );
    let clients = command.clients();
    let (deferred, queued) = item.take_pins();
    for pin in [deferred, queued]
        .into_iter()
        .flatten()
    {
        ClientView::new(clients, pin.client()).release_pin(pin);
    }
}

/// A registered window with the inherited defaults needed by production pane construction.
pub(crate) fn window(server: ServerBorrow<'_>, size: Size) -> WindowKey {
    initialize_options(server.mux());
    window_lifecycle::create_window(server, size.width, size.height, 0, 0)
}

/// Three indexed panes with the first active and the second remembered as the last pane.
pub(crate) fn link_window(server: ServerBorrow<'_>, session: SessionKey, index: i32, name: &[u8]) -> WinLinkKey {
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
    let [first, second] = server
        .mux()
        .with_registry_mut(|registry| {
            let window = registry
                .window_mut(window)
                .unwrap();
            window.rename(BString::from(name));
            window
                .options_mut()
                .set_number(b"pane-base-index", 1);
            window
                .options_mut()
                .set_number(b"pane-border-status", 0);
            let panes = [window.panes()[0], window.panes()[1]];
            window.set_active(Some(panes[0]));
            panes
        });
    pane_selection::set_active_pane(server, window, second, false);
    pane_selection::set_active_pane(server, window, first, false);
    let link = session_links::attach(server, session, window, index).unwrap();
    server
        .mux()
        .with_registry_mut(|registry| {
            let session = registry
                .session_mut(session)
                .unwrap();
            if session
                .current_key()
                .is_none()
            {
                session.set_current_key(Some(link));
            }
        });
    link
}

/// Non-command defaults can be installed directly, without parsing while an option store is borrowed.
pub(crate) fn initialize_options(mux: mux_borrow::MuxBorrow<'_>) {
    let globals = mux.globals();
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
        let mut store = store.borrow_mut();
        if store
            .get_only(
                definition
                    .name
                    .as_bytes(),
            )
            .is_none()
        {
            store.set_default(definition, None);
        }
    }
}

/// Finishes an empty startup through the same queued completion as the server.
pub(crate) fn finish_loading(command: CommandBorrow<'_>, io: &mut ServerIo<'_>) {
    let mux = command.mux();
    let globals = mux.globals();
    globals
        .global_options()
        .borrow_mut()
        .set_default(OptionDef::find(b"history-file").unwrap(), None);
    start_cfg(command);
    cmdq_next(command, None, io);
    if let Some(client) = globals.cfg_client() {
        cmdq_next(command, Some(client), io);
    }
    assert!(
        command
            .clients()
            .config()
            .is_finished(),
        "config completion did not run"
    );
}

/// Admits a client through production creation, then configures the requested test scene.
fn register_client(
    core: &CommandFixture,
    name: &[u8],
    flags: ClientFlags,
    session: Option<SessionKey>,
) -> ClientKey {
    use soma_client::client_flags::ClientFlags;
    use soma_client::client_messages::ClientIdentify;
    use soma_test_harness::local_runtime::{self, LocalRuntime};

    let runtime = if local_runtime::is_entered() {
        None
    } else {
        Some(LocalRuntime::try_new().unwrap())
    };
    let entered = runtime
        .as_ref()
        .map(|runtime| runtime.enter());
    let mut io = FixtureIo::new(Rc::clone(
        core.mux_borrow()
            .streams()
            .io(),
    ));
    let (socket, _peer) = UnixStream::pair().unwrap();
    let key = {
        let (_, peers) = io.io_context_and_peers();
        lifecycle::create_client_from_fd(core.client_borrow(), socket.into(), peers)
    };
    client_lifecycle::initialize_view(core.server_borrow(), key);
    let identify = ClientIdentify::new(core.client_borrow(), key);
    identify.ttyname(name);
    identify.finish();
    let view = ClientView::new(core.client_borrow(), key);
    view.close_loss_peer();
    view.update(|client| {
        if let Some(table) = client.clear_key_table() {
            table.release();
        }
        client.apply_flags(flags, ClientFlags::all() & !flags);
    });
    core.client_borrow()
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
