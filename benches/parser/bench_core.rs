//! Benchmark-owned stores assembled through the same public borrow bundles as the role root.

use std::cell::{Cell, RefCell};
use std::num::NonZeroU64;
use std::rc::Rc;
use std::time::Instant;

use bstr::BString;
use jiff::Timestamp;
use soma_buffer::paste_store::BufferState;
use soma_client::client_borrow::{ClientBorrow, ClientBorrowInit};
use soma_client::client_state::ClientState;
use soma_client::file::client_file_owners::ClientFileOwners;
use soma_command::command_borrow::{CommandBorrow, CommandBorrowInit};
use soma_command::pending::copy_job::CopyJobs;
use soma_command::pending::file_operation::FileOperations;
use soma_command::pending::run_shell::RunShellStore;
use soma_command::pending::source_file::SourceFiles;
use soma_command::queue::command_state::CommandState;
use soma_config::config_globals::ConfigGlobals;
use soma_config::config_state::ConfigState;
use soma_config::key_bindings::key_bindings::KeyBindings;
use soma_control::control_store::ControlStore;
use soma_emulator::emulator_state::EmulatorState;
use soma_emulator::pane_screen_store::PaneScreenStore;
use soma_emulator::style_links::StyleHyperlinkStore;
use soma_events::event_dispatch_state::EventDispatchState;
use soma_events::event_monitor_state::EventMonitorState;
use soma_events::events_borrow::EventsBorrow;
use soma_events::hooks::hook_monitor_registry::HookMonitorRegistry;
use soma_events::monitor::monitor_borrow::MonitorBorrow;
use soma_format::format_borrow::{FormatBorrow, FormatBorrowInit};
use soma_format::format_start_state::FormatStartState;
use soma_format::jobs::format_job_store::FormatJobStore;
use soma_grid::hyperlinks::HyperlinkStore;
use soma_handlers::table;
use soma_id::root_id::RootId;
use soma_job::job_requests::JobRequests;
use soma_log::text_diagnostics::LoggedCharacterTable;
use soma_mux::deferred_free::{DeferredFree, DeferredFreeQueue};
use soma_mux::emulator_settings;
use soma_mux::mux_borrow::{MuxBorrow, MuxBorrowInit};
use soma_mux::mux_state::MuxState;
use soma_pane_io::pane_streams::PaneStreamState;
use soma_pane_process::pane_processes::PaneProcessState;
use soma_platform::account::HomeDirectory;
use soma_queue::queue_store::QueueStore;
use soma_queue::wait_state::WaitState;
use soma_resource::io::Io;
use soma_server::event_dispatch;
use soma_server::server_borrow::ServerBorrow;
use soma_server::server_state::ServerState;
use soma_text::width::width_table::WidthTable;
use soma_time::time_locale::TimeLocale;
use soma_timer::deadlines::DispatchOrders;
use soma_timer::turn_time::TurnTime;
use soma_tty::tty_state::TtyState;
use soma_turn::deferred_frees::DeferredFrees;
use soma_turn::pending_work::PendingWork;
use soma_turn::turn_clock::TurnClock;
use soma_ui::client_view_store::ClientViewStore;
use soma_ui::mode::list::tree_continuations::TreeContinuations;
use soma_ui::pane_ui_state::PaneUiState;
use soma_ui::prompt::history::PromptHistory;
use soma_ui::status::message_log::MessageLog;
use soma_ui::ui_borrow::{UiBorrow, UiBorrowInit};
use soma_ui::ui_timer::UiTimerTable;
use soma_ui::window_ui_state::WindowUiState;

/// Owns production stores in role-root destruction order without starting any role or executing commands.
pub(crate) struct BenchCore {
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
    run_shells: RunShellStore,
    file_operations: FileOperations,
    files: ClientFileOwners,
    format_jobs: FormatJobStore,
    ranks: DispatchOrders,
    emulator: EmulatorState,
    deferred_free: DeferredFrees<DeferredFree>,
    format_start: FormatStartState,
    job_requests: JobRequests,
    pending_work: PendingWork,
    next_mode_instance: Cell<u64>,
    ui_timers: UiTimerTable,
    server: ServerState,
    turn_clock: TurnClock,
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
    source_files: SourceFiles,
    copy_jobs: CopyJobs,
    tree_continuations: TreeContinuations,
    message_log: MessageLog,
    prompt_history: PromptHistory,
}

impl DeferredFreeQueue for BenchCore {
    fn defer_free(&self, deferred: DeferredFree) {
        self.deferred_free
            .push(deferred, &self.pending_work);
    }
}

impl BenchCore {
    /// Creates empty stores without option defaults or operating-system resources.
    pub(crate) fn new() -> Self {
        // Screens, hyperlink stores and borrow bundles share these tables, as in the production root.
        let widths = Rc::new(WidthTable::default());
        let hyperlink_store = Rc::new(RefCell::new(HyperlinkStore::new(Rc::clone(&widths))));
        Self {
            hook_monitors: HookMonitorRegistry::default(),
            window_ui: WindowUiState::new(),
            process: PaneProcessState::new(),
            // The bench owns the resource table; no pane opens a stream in parser benches.
            streams: PaneStreamState::new(Rc::new(Io::default())),
            mux: MuxState::new(),
            screens: PaneScreenStore::default(),
            pane_ui: PaneUiState::new(),
            controls: ControlStore::new(),
            clients: ClientState::new(),
            client_views: ClientViewStore::new(),
            monitors: EventMonitorState::new(),
            run_shells: RunShellStore::new(),
            file_operations: FileOperations::default(),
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
            turn_clock: TurnClock::default(),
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
            source_files: SourceFiles::default(),
            copy_jobs: CopyJobs::default(),
            tree_continuations: TreeContinuations::default(),
            message_log: MessageLog::new(),
            prompt_history: PromptHistory::new(),
        }
    }

    /// Assembles command inputs with production executor bindings.
    pub(crate) fn command_borrow(&self) -> CommandBorrow<'_> {
        CommandBorrow::new(CommandBorrowInit {
            server: self.server_borrow(),
            executor: &table::EXECUTOR,
            run_shells: &self.run_shells,
            file_operations: &self.file_operations,
            command_state: &self.command_state,
            source_files: &self.source_files,
            copy_jobs: &self.copy_jobs,
            tree_continuations: &self.tree_continuations,
        })
    }

    /// Assembles server inputs with production event recipients.
    pub(crate) fn server_borrow(&self) -> ServerBorrow<'_> {
        ServerBorrow::new(self.ui_borrow(), &self.controls, &self.wait_for, &self.server, &event_dispatch::SINKS)
    }

    /// Borrows presentation state without starting a terminal or role task.
    pub(crate) fn ui_borrow(&self) -> UiBorrow<'_> {
        UiBorrow::new(UiBorrowInit {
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

    /// Borrows the model stores and parser environment.
    pub(crate) fn mux_borrow(&self) -> MuxBorrow<'_> {
        MuxBorrow::new(MuxBorrowInit {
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

    /// Borrows client and queue state with the benchmark's fixed root identity.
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
            root: RootId::from_raw(NonZeroU64::MIN),
        })
    }

    /// Borrows event subscriptions without registering benchmark-only recipients.
    pub(crate) fn events_borrow(&self) -> EventsBorrow<'_> {
        EventsBorrow::new(self.monitor_borrow(), &self.event_dispatch, &self.hook_monitors)
    }

    /// Borrows live format inputs with a deterministic POSIX time locale.
    pub(crate) fn format_borrow(&self) -> FormatBorrow<'_> {
        FormatBorrow::new(FormatBorrowInit {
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

    /// Borrows the event monitor registry and its format inputs.
    pub(crate) fn monitor_borrow(&self) -> MonitorBorrow<'_> {
        MonitorBorrow::new(self.format_borrow(), &self.monitors)
    }
}
