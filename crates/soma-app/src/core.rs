use std::cell::{Cell, OnceCell, RefCell};
use std::mem;
use std::num::NonZeroU64;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll};
use std::time::Instant;

use bstr::BString;
use jiff::Timestamp;
use soma_buffer::paste_store::BufferState;
use soma_client::client_borrow::ClientBorrow;
use soma_client::client_state::ClientState;
use soma_client::file::client_file_owners::ClientFileOwners;
use soma_command::command_borrow;
use soma_command::pending::file_operation::FileOperations;
use soma_command::queue::command_state::CommandState;
use soma_command::queue::executor::Executor;
use soma_config::config_globals::ConfigGlobals;
use soma_config::config_state::ConfigState;
use soma_config::options::option_owner::OptionOwner;
use soma_config::{key_bindings, option_monitor};
use soma_control::control_borrow;
use soma_control::control_store::ControlStore;
use soma_emulator::emulator_state::EmulatorState;
use soma_emulator::pane_screen_store::PaneScreenStore;
use soma_emulator::style_links::StyleHyperlinkStore;
use soma_events::event_dispatch_state::EventDispatchState;
use soma_events::event_monitor_state::EventMonitorState;
use soma_events::{events_borrow, hooks, monitor};
use soma_format::format_borrow;
use soma_format::format_start_request::FormatStartRequest;
use soma_format::format_start_state::FormatStartState;
use soma_format::jobs::format_job_store::FormatJobStore;
use soma_grid::hyperlinks::HyperlinkStore;
use soma_handlers::table;
use soma_id::model_key::ClientFileKey;
use soma_id::root_id::RootId;
use soma_job::job_registry::{JobRegistry, JobRequest};
use soma_job::job_requests::JobRequests;
use soma_log::text_diagnostics::LoggedCharacterTable;
use soma_mux::deferred_free::{DeferredFree, DeferredFreeQueue};
use soma_mux::emulator_settings;
use soma_mux::mux_borrow::MuxBorrow;
use soma_mux::mux_state::MuxState;
use soma_mux::options::option_view::OptionView;
use soma_mux::options::option_views::OptionViews;
use soma_pane_io::pane_streams::PaneStreamState;
use soma_pane_process::pane_processes::PaneProcessState;
use soma_platform::account::HomeDirectory;
use soma_queue::queue_store::QueueStore;
use soma_queue::wait_state::WaitState;
use soma_resource::io::Io;
use soma_runtime::fd::ReactorOpener;
use soma_server::event_dispatch::SinkExecutor;
use soma_server::server_io::ServerIo;
use soma_server::server_state::ServerState;
use soma_server::{event_dispatch, server_borrow};
use soma_text::width::width_table::WidthTable;
use soma_time::time_locale::TimeLocale;
use soma_timer::deadlines::DispatchOrders;
use soma_timer::turn_time::TurnTime;
use soma_tty::tty_state::TtyState;
use soma_turn::deferred_frees::DeferredFrees;
use soma_turn::pending_work::PendingWork;
use soma_turn::scheduler::Spawner;
use soma_turn::turn_clock::TurnClock;
use soma_ui::client_view_store::ClientViewStore;
use soma_ui::pane_ui_state::PaneUiState;
use soma_ui::prompt::history::PromptHistory;
use soma_ui::status::message_log::MessageLog;
use soma_ui::ui_borrow::UiBorrow;
use soma_ui::ui_timer::UiTimerTable;
use soma_ui::window_ui_state::WindowUiState;

use crate::control_probe::ControlProbes;
use crate::phases::JOB;
use crate::role::client::client_role::ClientRole;
use crate::role_timers;
use crate::role_timers::{ROLE_TIMER_TABLES, RoleCutoffs, RoleDue, RoleTimerTable};

/// Composition root for the synchronous state of one client or server process role.
///
/// Owns the model registry, presentation companions, options, environment, deadlines and deferred work; this replaces
/// role-global state such as the options and environment in upstream `tmux.c`.
/// `CoreOwner` shares it through `Arc`, but its cells and `Rc` values keep it on the role thread.
/// The driver waits outside domain borrows, then dispatches ordinary synchronous calls against
/// this root. All streams share its resource table; jobs live here while peers live in the
/// driver's I/O state. Registry borrows must end before reentrant
/// callbacks or owner destruction; queued frees are reclaimed at turn boundaries.
pub(crate) struct CoreState {
    handle: RootId,
    time_locale: TimeLocale,
    // The command and event-recipient bindings this root's borrow packs carry; fixed when the role starts.
    executor: &'static Executor,
    sinks: &'static SinkExecutor,
    // Registration metadata has no drop effects and precedes model and event owners.
    hook_monitors: hooks::hook_monitor_registry::HookMonitorRegistry,
    // The driver installs its admission handle once; it has no model-owner drop effects.
    spawner: OnceCell<Spawner>,
    // Probe requests copied out of control input; they name clients and streams but own neither.
    control_probes: ControlProbes,
    // Jobs (their stream handles and task scopes) drop first among owners, as when the driver's I/O state held them
    // ahead of the root.
    jobs: OnceCell<RefCell<JobRegistry>>,
    // Declared before model stores so residual menu cancellation still sees window/pane owners.
    // Preserve the pre-split observable order: menu cancellation before pane teardown.
    window_ui: WindowUiState,
    // Process/IO owners release before model owners: pinned bare-drop order closes streams first.
    // Process records hold only bytes and ids, so releasing them all before the streams keeps that order.
    process: PaneProcessState,
    streams: PaneStreamState,
    // Requests hold only job identities, so their drop position moves no callback destruction.
    job_requests: JobRequests,
    // Preserve the former ModelRegistry field drop order:
    // mux owners -> pane presentation -> clients -> monitors -> files -> format jobs.
    mux: MuxState,
    // Screen handles follow model owners; weak parser cleanup cannot upgrade a dying root.
    screens: PaneScreenStore,
    // Preserve pinned bare-drop order: stream close -> mode state -> prompt captures -> parser entity.
    // Bare drop runs no prompt `on_free`; owners release prompts explicitly before shutdown disposal.
    pane_ui: PaneUiState,
    // Protocol endpoints must be released before client peer/identified descriptor owners on shutdown.
    controls: ControlStore,
    clients: ClientState,
    // Presentation follows client terminal/input destruction, including whole-root disposal.
    client_views: ClientViewStore,
    monitors: EventMonitorState,
    // Captured business owners precede file records, matching terminal callback destruction.
    file_operations: FileOperations,
    files: ClientFileOwners,
    // Cached jobs still drop after file owners, not with pending starts.
    format_jobs: FormatJobStore,
    // The role's one issuer of equal-time timer ranks; the timer records live in each domain's own table.
    ranks: DispatchOrders,
    // Parser entities still drop before deferred work; shared style/link owners stay later.
    emulator: EmulatorState,
    deferred_free: DeferredFrees<DeferredFree>,
    // Keep the start FIFO before the pending-work waker; its former later issuer has no Drop.
    format_start: FormatStartState,
    pending_work: PendingWork,
    next_mode_instance: Cell<u64>,
    turn_requested: Cell<bool>,
    // Pure timer records without drop effects, beside the mode identities that own most of them.
    ui_timers: UiTimerTable,
    server: ServerState,
    // The turn samples have no drop effects; keep them beside the server's former clock owner.
    turn_clock: TurnClock,
    turn_time: TurnTime,
    // Keep global options and environment after server state and clock, before startup/path/client owners.
    config_globals: ConfigGlobals,
    start_time: Cell<Timestamp>,
    socket_path: RefCell<BString>,
    home: HomeDirectory,
    client_role: OnceCell<ClientRole>,
    buffers: BufferState,
    config: ConfigState,
    key_bindings: key_bindings::key_bindings::KeyBindings,
    // Preserve terminal list -> log file -> parameter variables, before dispatch captures.
    tty: TtyState,
    // Dispatch captures still drop after terminal state, not alongside the earlier monitor owners.
    event_dispatch: EventDispatchState,
    // Wait registrations still drop after dispatch captures and before shared text/link and queue owners.
    wait_for: WaitState,
    widths: Rc<WidthTable>,
    characters: Rc<LoggedCharacterTable>,
    style_hyperlinks: StyleHyperlinkStore,
    hyperlink_store: Rc<RefCell<HyperlinkStore>>,
    // Queue items and list groups drop before the command tasks that own their captured work.
    queue_store: QueueStore,
    command_state: CommandState,
    // Owned message bytes only; nothing captures it, so its drop position is free.
    message_log: MessageLog,
    // Keep history last, after all presentation and command owners have released their captures.
    prompt_history: PromptHistory,
}

impl DeferredFreeQueue for CoreState {
    fn defer_free(&self, deferred: DeferredFree) {
        self.deferred_free
            .push(deferred, &self.pending_work);
    }
}

impl CoreState {
    /// Lends live command inputs (server bundle, command-owned stores and the command table's queue bindings)
    /// without borrowing cells.
    pub(crate) fn command_borrow(&self) -> command_borrow::CommandBorrow<'_> {
        command_borrow::CommandBorrow::new(command_borrow::CommandBorrowInit {
            server: self.server_borrow(),
            executor: self.executor,
            file_operations: &self.file_operations,
            command_state: &self.command_state,
        })
    }

    /// Lends live server inputs without borrowing cells, sampling options or retaining owners.
    pub(crate) fn server_borrow(&self) -> server_borrow::ServerBorrow<'_> {
        server_borrow::ServerBorrow::new(
            self.ui_borrow(),
            &self.controls,
            &self.wait_for,
            &self.server,
            self.sinks,
        )
    }

    /// Lends the role's jobs and turn request without taking a cell borrow or retaining the root.
    pub(crate) fn server_io(&self) -> ServerIo<'_> {
        ServerIo::new(
            self.jobs
                .get()
                .expect("role driver has not installed its scheduler"),
            &self.turn_requested,
        )
    }

    /// Consumes the explicit request that lets the driver bypass its next wait.
    pub(super) fn take_core_turn_request(&self) -> bool {
        self.turn_requested
            .replace(false)
    }

    /// Lends presentation stores and lower-context packs without borrowing cells or sampling policy.
    pub(crate) fn ui_borrow(&self) -> UiBorrow<'_> {
        UiBorrow::new(soma_ui::ui_borrow::UiBorrowInit {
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

    /// Lends live mux data without borrowing stores, sampling options or retaining owners.
    pub(crate) fn mux_borrow(&self) -> MuxBorrow<'_> {
        MuxBorrow::new(soma_mux::mux_borrow::MuxBorrowInit {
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

    /// Lends live formatter state without taking cell borrows or retaining additional owners.
    pub(crate) fn format_borrow(&self) -> format_borrow::FormatBorrow<'_> {
        format_borrow::FormatBorrow::new(format_borrow::FormatBorrowInit {
            clients: self.client_borrow(),
            jobs: &self.format_jobs,
            job_requests: &self.job_requests,
            starts: &self.format_start,
            buffers: &self.buffers,
            time_locale: &self.time_locale,
            start_time: &self.start_time,
            socket_path: &self.socket_path,
            style_links: &self.style_hyperlinks,
            presentation: &self.pane_ui,
        })
    }

    /// Builds an unshared, empty root with POSIX time formatting, the production command and event tables, and
    /// initial identity sequences.
    /// Does not install a client role, runtime, signal receivers or process environment snapshot.
    pub(crate) fn new() -> Self {
        let io = Rc::new(Io::new(&ReactorOpener));
        let widths = Rc::new(WidthTable::default());
        let characters = Rc::new(LoggedCharacterTable::default());
        let hyperlink_store = Rc::new(RefCell::new(HyperlinkStore::new(Rc::clone(&widths))));
        let style_hyperlinks = StyleHyperlinkStore::with_store(Rc::clone(&hyperlink_store));
        Self {
            handle: Self::allocate_root_id(),
            time_locale: TimeLocale::POSIX,
            executor: &table::EXECUTOR,
            sinks: &event_dispatch::SINKS,
            hook_monitors: hooks::hook_monitor_registry::HookMonitorRegistry::default(),
            spawner: OnceCell::new(),
            control_probes: ControlProbes::default(),
            jobs: OnceCell::new(),
            window_ui: WindowUiState::new(),
            process: PaneProcessState::new(),
            streams: PaneStreamState::new(io),
            job_requests: JobRequests::new(),
            mux: MuxState::new(),
            screens: PaneScreenStore::default(),
            pane_ui: PaneUiState::new(),
            controls: ControlStore::new(),
            clients: ClientState::new(),
            client_views: ClientViewStore::new(),
            monitors: EventMonitorState::new(),
            file_operations: FileOperations::default(),
            files: ClientFileOwners::new(),
            format_jobs: FormatJobStore::new(),
            ranks: DispatchOrders::default(),
            emulator: EmulatorState::new(emulator_settings::default_emulator_settings()),
            deferred_free: DeferredFrees::default(),
            format_start: FormatStartState::new(),
            pending_work: PendingWork::default(),
            next_mode_instance: Cell::new(1),
            turn_requested: Cell::new(false),
            ui_timers: UiTimerTable::default(),
            server: ServerState::new(),
            turn_clock: TurnClock::default(),
            turn_time: TurnTime::new(Instant::now()),
            config_globals: ConfigGlobals::new(),
            start_time: Cell::new(Timestamp::UNIX_EPOCH),
            socket_path: RefCell::new(BString::default()),
            home: HomeDirectory::default(),
            client_role: OnceCell::new(),
            buffers: BufferState::default(),
            config: ConfigState::new(),
            key_bindings: key_bindings::key_bindings::KeyBindings::new(),
            tty: TtyState::new(),
            event_dispatch: EventDispatchState::new(),
            wait_for: WaitState::new(),
            widths,
            characters,
            style_hyperlinks,
            hyperlink_store,
            queue_store: QueueStore::new(),
            command_state: CommandState::new(),
            message_log: MessageLog::new(),
            prompt_history: PromptHistory::new(),
        }
    }

    /// Mints a process-wide root identity; reaching zero after serial wrap is a fatal exhaustion.
    fn allocate_root_id() -> RootId {
        static NEXT: AtomicU64 = AtomicU64::new(1);

        let raw = NEXT.fetch_add(1, Ordering::Relaxed);
        let Some(id) = NonZeroU64::new(raw) else {
            soma_log::fatalx!("role root identity exhausted");
        };
        RootId::from_raw(id)
    }

    /// Fixes the startup locale and the command and event tables before sharing the new role root with role tasks.
    #[allow(
        clippy::arc_with_non_send_sync,
        reason = "the root stays on its role thread until its cells are thread-safe"
    )]
    pub(super) fn shared_with(
        time_locale: TimeLocale,
        executor: &'static Executor,
        sinks: &'static SinkExecutor,
    ) -> Arc<Self> {
        let mut state = Self::new();
        state.time_locale = time_locale;
        state.executor = executor;
        state.sinks = sinks;
        Arc::new(state)
    }

    /// Releases hook-monitor cleanups and removes event payloads while the root is still live.
    /// Payload destructors run after the registry borrow ends because they may re-enter the root.
    pub(super) fn release_event_cleanups(&self) {
        // Step 1: release registrations outside registry borrows in storage order.
        for key in self
            .hook_monitors
            .keys()
        {
            hooks::hook_monitor_state::release_hook_monitor(
                self.events_borrow(),
                option_monitor::OptionMonitor::new(key),
            );
        }
        // Captured payloads drop outside the registry borrow while the owner is strong.
        let registry = self
            .event_dispatch
            .with_registry_mut(mem::take);
        drop(registry);
    }

    /// This root's process-unique identity, recorded by deadlines and clients so they can name their owner
    /// without holding a reference to it.
    pub(crate) fn handle(&self) -> RootId {
        self.handle
    }

    /// Installs task admission and the role's job registry before any sessions start.
    pub(super) fn install_scheduler(&self, spawner: Spawner) {
        // Jobs share the role's stream table so all stream buffers have one owner and census.
        let io = Rc::clone(
            self.streams
                .io(),
        );
        let jobs = JobRegistry::new(io, spawner.clone(), JOB);
        assert!(
            self.spawner
                .set(spawner)
                .is_ok(),
            "role spawner is already installed"
        );
        assert!(
            self.jobs
                .set(RefCell::new(jobs))
                .is_ok(),
            "role jobs are already installed"
        );
    }

    /// Admits tasks to the role driver's scheduler without borrowing the driver.
    pub(crate) fn spawner(&self) -> &Spawner {
        self.spawner
            .get()
            .expect("role driver has not installed its spawner")
    }

    /// Probe requests the control input tasks hand to the driver.
    pub(crate) fn control_probes(&self) -> &ControlProbes {
        &self.control_probes
    }

    /// Installs the client-process state after connection selects the client role.
    /// Panics if a role was already installed; installation is a one-time bootstrap operation.
    pub(crate) fn install_client_role(&self, client_role: ClientRole) {
        assert!(
            self.client_role
                .set(client_role)
                .is_ok(),
            "client role is already installed"
        );
    }

    /// Assembles live model-owned options and global defaults without borrowing their cells.
    pub(crate) fn option_views(&self) -> OptionViews<'_> {
        OptionViews::new(&self.mux, &self.config_globals)
    }

    /// Begins an inherited option read at `owner`.
    pub(crate) fn options(&self, owner: OptionOwner) -> OptionView<'_> {
        self.option_views()
            .at(owner)
    }

    /// Records when the server started, as `#{start_time}` reports it; set once by the server role at startup.
    pub(crate) fn set_start_time(&self, start_time: Timestamp) {
        self.start_time
            .set(start_time);
    }

    /// Records the resolved server socket path (raw bytes) before the client role connects, for `#{socket_path}`
    /// and the server it may start.
    pub(crate) fn set_socket_path(&self, socket_path: BString) {
        *self
            .socket_path
            .borrow_mut() = socket_path;
    }

    /// The client-process role, once installed; `None` in a server, or before installation.
    pub(crate) fn installed_client_role(&self) -> Option<&ClientRole> {
        self.client_role
            .get()
    }

    /// Borrows the installed client-process role for one synchronous operation.
    /// Panics before client-role installation; server callers must not use this entry point.
    pub(crate) fn with_client_role<R>(&self, use_role: impl FnOnce(&ClientRole) -> R) -> R {
        let client_role = self
            .client_role
            .get()
            .expect("client role is not installed");
        use_role(client_role)
    }

    /// Lends the wall time the server samples at the start of each turn.
    pub(crate) fn turn_clock(&self) -> &TurnClock {
        &self.turn_clock
    }

    /// Lends the monotonic time the driver samples whenever the role wakes; timers are armed from it.
    pub(crate) fn turn_time(&self) -> &TurnTime {
        &self.turn_time
    }

    /// Assembles live monitor inputs without borrowing any of their stores.
    pub(crate) fn monitor_borrow(&self) -> monitor::monitor_borrow::MonitorBorrow<'_> {
        monitor::monitor_borrow::MonitorBorrow::new(self.format_borrow(), &self.monitors)
    }

    /// Lends live event state and lower-layer packs without acquiring any store guards.
    pub(crate) fn events_borrow(&self) -> events_borrow::EventsBorrow<'_> {
        events_borrow::EventsBorrow::new(self.monitor_borrow(), &self.event_dispatch, &self.hook_monitors)
    }

    /// Lends control-mode state; process and deadline data stay in the lower mux pack.
    pub(crate) fn control_borrow(&self) -> control_borrow::ControlBorrow<'_> {
        control_borrow::ControlBorrow::new(self.events_borrow(), &self.controls)
    }

    /// Assembles live client inputs without sampling configuration or taking store guards.
    pub(crate) fn client_borrow(&self) -> ClientBorrow<'_> {
        ClientBorrow::new(soma_client::client_borrow::ClientBorrowInit {
            mux: self.mux_borrow(),
            clients: &self.clients,
            files: &self.files,
            queue: &self.queue_store,
            bindings: &self.key_bindings,
            characters: &self.characters,
            config: &self.config,
            tty: &self.tty,
            clock: &self.turn_clock,
            pending_work: &self.pending_work,
            home: &self.home,
            root: self.handle(),
        })
    }

    /// Reports whether shutdown has drained both registry-owned async domains.
    pub(super) fn file_and_format_owners_empty(&self) -> bool {
        let files_empty = self
            .files
            .with_registry(|registry| {
                registry
                    .client_file_keys_all()
                    .next()
                    .is_none()
            });
        files_empty
            && self
                .format_jobs
                .with_registry(|registry| {
                    registry
                        .format_job_keys_all()
                        .next()
                        .is_none()
                })
    }

    /// Every timer table of the role, in [`RoleCutoffs`] order.
    fn timer_tables(&self) -> [&dyn RoleTimerTable; ROLE_TIMER_TABLES] {
        let command = self
            .command_borrow()
            .command_timers();
        [
            self.server
                .timers()
                .records(),
            self.emulator
                .timers()
                .records(),
            self.mux
                .timers()
                .records(),
            self.clients
                .timers()
                .records(),
            self.monitors
                .timers()
                .records(),
            self.ui_timers
                .records(),
            self.tty
                .timers()
                .records(),
            command
                .table()
                .records(),
        ]
    }

    /// Freezes, together, the revisions of every timer table eligible for one bounded driver turn.
    pub(crate) fn deadline_revision_cutoff(&self) -> RoleCutoffs {
        role_timers::cutoffs(self.timer_tables())
    }

    /// Removes the eligible timer with the earliest `(due time, rank)` across all tables, without carrying a
    /// table borrow into dispatch.
    pub(crate) fn pop_due(&self, now: Instant, cutoffs: RoleCutoffs) -> Option<RoleDue> {
        role_timers::pop_due(self.timer_tables(), now, cutoffs)
    }

    /// The earliest due time across every timer table, for the driver's one sleep; `None` when nothing is armed.
    pub(super) fn next_timer_due(&self) -> Option<Instant> {
        role_timers::next_due(self.timer_tables())
    }

    /// Freezes the reclamation entries eligible for a turn, capped by its dispatch budget.
    pub(crate) fn deferred_free_turn_cutoff(&self, budget: usize) -> usize {
        self.deferred_free
            .turn_cutoff(budget)
    }

    /// Takes one FIFO reclamation key within the frozen count, or `None` when the turn is exhausted.
    pub(crate) fn pop_deferred_free(&self, remaining: &mut usize) -> Option<DeferredFree> {
        self.deferred_free
            .pop(remaining)
    }

    /// Freezes this turn's file completions so reentrant enqueues wait for a later turn.
    pub(crate) fn file_done_turn_cutoff(&self, budget: usize) -> usize {
        self.files
            .file_done()
            .borrow()
            .turn_cutoff(budget)
    }

    /// Takes one FIFO file completion within the frozen count; an empty or exhausted turn yields `None`.
    pub(crate) fn pop_file_done(&self, remaining: &mut usize) -> Option<ClientFileKey> {
        self.files
            .file_done()
            .borrow_mut()
            .pop_before_cutoff(remaining)
    }

    /// Freezes the format starts eligible for a turn, capped by the caller's budget.
    pub(super) fn format_start_turn_cutoff(&self, budget: usize) -> usize {
        self.format_start
            .turn_cutoff(budget)
    }

    /// Takes one FIFO format start within the frozen count, or `None` when no eligible entry remains.
    pub(super) fn pop_format_start(&self, remaining: &mut usize) -> Option<FormatStartRequest> {
        self.format_start
            .pop_before_cutoff(remaining)
    }

    /// Freezes this turn's owned job operations, excluding operations enqueued during dispatch.
    pub(super) fn job_request_turn_cutoff(&self, budget: usize) -> usize {
        self.job_requests
            .queue()
            .borrow()
            .turn_cutoff(budget)
    }

    /// Transfers one eligible FIFO job operation to the driver, or `None` for an empty or exhausted turn.
    pub(super) fn pop_job_request(&self, remaining: &mut usize) -> Option<JobRequest> {
        self.job_requests
            .queue()
            .borrow_mut()
            .pop_before_cutoff(remaining)
    }

    /// Whether terminal file completions remain queued for a future turn.
    pub(crate) fn has_file_done(&self) -> bool {
        self.files
            .file_done()
            .borrow()
            .has_pending()
    }

    /// Whether format starts remain queued, including starts outside the current turn's cutoff.
    pub(crate) fn has_format_start(&self) -> bool {
        self.format_start
            .has_pending()
    }

    /// Whether owned job operations remain queued for driver dispatch.
    pub(crate) fn has_job_request(&self) -> bool {
        self.job_requests
            .queue()
            .borrow()
            .has_pending()
    }

    /// Appends one terminal file completion by stable model identity and wakes the role.
    /// The caller is responsible for enqueueing each completion only once.
    pub(crate) fn enqueue_file_done(&self, file: ClientFileKey) {
        self.files
            .enqueue_done(file, &self.pending_work);
    }

    /// Rejects future format-start admission and wakes the role to drain already queued owners.
    /// Other queue families retain their existing enqueue semantics.
    pub(crate) fn begin_shutdown(&self) {
        self.pending_work
            .begin_shutdown();
    }

    /// Reports queued file, format or job work, otherwise registers the role's pending-work waker.
    /// Deferred frees are checked separately by the driver before it starts waiting.
    pub(super) fn poll_pending_work(&self, context: &mut Context<'_>) -> Poll<()> {
        if self.has_file_done() || self.has_format_start() || self.has_job_request() {
            return Poll::Ready(());
        }
        self.pending_work
            .register(context);
        Poll::Pending
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use crate::core_owner::CoreOwner;

    /// A shared production root without a role owner's orderly-shutdown guard.
    pub(crate) fn shared_core() -> Arc<CoreState> {
        CoreState::shared_with(TimeLocale::POSIX, &table::EXECUTOR, &event_dispatch::SINKS)
    }

    /// A role owner with the POSIX time locale and the production tables, as a test's root.
    pub(crate) fn test_core() -> CoreOwner {
        tables_core(&table::EXECUTOR, &event_dispatch::SINKS)
    }

    /// A role owner whose queue and event recipients run through the test's own immutable tables.
    pub(crate) fn tables_core(executor: &'static Executor, sinks: &'static SinkExecutor) -> CoreOwner {
        CoreOwner::new(TimeLocale::POSIX, executor, sinks)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::mem::{needs_drop, size_of};
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::task::{Context, Wake, Waker};

    use soma_client::client_timer::ClientTimer;
    use soma_emulator::emulator_timer::{EmulatorTimer, EmulatorTimerOwner, InputDeadlineOwner, ParserTimer};
    use soma_events::monitor::monitor_timer::MonitorTimer;
    use soma_format::format_tree::{FormatFlags, FormatTree};
    use soma_format::jobs::cache_identity::FormatTag;
    use soma_id::model_key::{ClientKey, MonitorKey, PaneKey, SessionKey, WindowKey};
    use soma_mux::mux_timer::{MuxTimer, MuxTimerOwner};
    use soma_pane_io::pane_io::PaneIo;
    use soma_pane_process::pane_process::PaneProcess;
    use soma_server::server_timer::{ServerTimer, ServerTimerOwner};
    use soma_text::utf8::utf8_char::Utf8DecodeStatus;
    use soma_timer::deadlines::DeadlineDispatchOrder;
    use soma_ui::ui_timer::{UiTimer, UiTimerOwner};

    use super::test_support::test_core;
    use super::*;
    use crate::core_owner::CoreOwner;
    use crate::test_fixtures::issued_key;

    /// Admits a real format job through expansion rather than writing the private start FIFO.
    fn enqueue_format_start(core: &CoreState, format: &[u8]) {
        let mut tree = FormatTree::new(core.format_borrow(), None, None, FormatTag::None, FormatFlags::empty());
        assert!(
            tree.expand(format)
                .is_empty()
        );
    }

    fn client(slot: u32) -> ClientKey {
        issued_key(slot, 1)
    }

    fn session(slot: u32) -> SessionKey {
        issued_key(slot, 1)
    }

    fn pane(slot: u32) -> PaneKey {
        issued_key(slot, 1)
    }

    fn file(slot: u32, generation: u32) -> ClientFileKey {
        issued_key(slot, generation)
    }

    fn order(rank: u64) -> DeadlineDispatchOrder {
        DeadlineDispatchOrder::new(rank).expect("test dispatch rank is nonzero")
    }

    /// Given one live role root, when another is created on its thread, then their handles differ.
    #[test]
    fn two_role_roots_coexist_on_one_thread() {
        // Given
        let first = test_core();

        // When
        let second = test_core();

        // Then
        assert_ne!(first.handle(), second.handle());
    }

    /// Given two roots, global stores borrow independently and changes remain local to their role.
    #[test]
    fn config_globals_keep_independent_borrows_and_role_state() {
        // Given
        let first = test_core();
        let second = test_core();
        let first_mux = first.mux_borrow();
        let second_mux = second.mux_borrow();
        let mut global = first_mux
            .globals()
            .global_options()
            .borrow_mut();
        let mut session = first_mux
            .globals()
            .global_session_options()
            .borrow_mut();
        let mut window = first_mux
            .globals()
            .global_window_options()
            .borrow_mut();
        let mut environment = first_mux
            .globals()
            .global_environment()
            .borrow_mut();
        assert_eq!(
            first_mux
                .globals()
                .cfg_client(),
            None
        );

        // When: all four guards remain held while the client identity changes.
        global.set_string(b"@global", b"global", false);
        session.set_string(b"@session", b"session", false);
        window.set_string(b"@window", b"window", false);
        environment.set(b"CONFIG_GLOBALS", b"first", false);
        first_mux
            .globals()
            .set_cfg_client(Some(client(1)));

        // Then
        assert!(
            global
                .get_only(b"@global")
                .is_some()
        );
        assert!(
            session
                .get_only(b"@session")
                .is_some()
        );
        assert!(
            window
                .get_only(b"@window")
                .is_some()
        );
        assert_eq!(
            environment
                .entries()
                .len(),
            1
        );
        assert_eq!(
            first_mux
                .globals()
                .cfg_client(),
            Some(client(1))
        );
        assert_eq!(
            second_mux
                .globals()
                .cfg_client(),
            None
        );
        for options in [
            second_mux
                .globals()
                .global_options(),
            second_mux
                .globals()
                .global_session_options(),
            second_mux
                .globals()
                .global_window_options(),
        ] {
            let options = options.borrow();
            assert_eq!(
                options
                    .entries()
                    .count(),
                0
            );
        }
        let second_environment = second_mux
            .globals()
            .global_environment()
            .borrow();
        assert_eq!(
            second_environment
                .entries()
                .len(),
            0
        );
        first_mux
            .globals()
            .set_cfg_client(None);
        assert_eq!(
            first_mux
                .globals()
                .cfg_client(),
            None
        );
    }

    mod cleanup_tokens {
        use super::*;

        /// Given an explicitly shared root, when its role owner drops, then the shared root remains usable.
        #[test]
        fn shared_root_outlives_the_role_owner_without_a_thread_binding() {
            // Given
            let owner = test_core();
            let root = owner.shared_state();
            let handle = owner.handle();
            let cleanup = Arc::downgrade(&owner.shared_state());

            // When
            drop(owner);

            // Then
            assert_eq!(root.handle(), handle);
            assert!(
                cleanup
                    .upgrade()
                    .is_some(),
                "shared root lost its cleanup token"
            );
            drop(root);
            assert!(
                cleanup
                    .upgrade()
                    .is_none(),
                "cleanup token retained the root"
            );
        }

        /// Given a shared role root, cleanup upgrades until its last owner is released.
        #[test]
        fn sharing_a_root_does_not_invalidate_cleanup_tokens() {
            // Given
            let owner = test_core();
            let token = Arc::downgrade(&owner.shared_state());

            // When
            let shared = owner.shared_state();

            // Then
            let root = token
                .upgrade()
                .expect("sharing invalidated the root");
            assert_eq!(root.handle(), owner.handle());
            drop(root);
            drop(shared);
            drop(owner);
            assert!(
                token
                    .upgrade()
                    .is_none(),
                "token kept the root alive"
            );
        }
    }

    mod time_locale {
        use std::time::Duration;

        use soma_test_harness::child_test::ChildTest;
        use soma_time::conversion::gmtime;

        use super::*;

        /// Given isolated locale environments, when roots are constructed, then startup captures LC_TIME
        /// precedence while test roots remain POSIX even under a non-English host locale.
        #[test]
        fn startup_selection_is_fixed_and_test_roots_stay_posix() {
            use std::env;
            let Ok(expected) = env::var("SOMA_TIME_ROOT_MONTH") else {
                for (all, time, lang, expected) in [
                    ("en_US.UTF-8", "zh_CN.UTF-8", "ru_RU.UTF-8", "January"),
                    ("", "zh_CN.UTF-8", "en_US.UTF-8", "一月"),
                    ("", "", "ru_RU.UTF-8", "января"),
                    ("C.UTF-8", "zh_CN.UTF-8", "ru_RU.UTF-8", "January"),
                    ("", "", "unknown-locale", "January"),
                    ("", "", "", "January"),
                ] {
                    let output = ChildTest::new(
                        "core::tests::time_locale::startup_selection_is_fixed_and_test_roots_stay_posix",
                    )
                    .env("SOMA_TIME_ROOT_MONTH", expected)
                    .env("LC_ALL", all)
                    .env("LC_TIME", time)
                    .env("LANG", lang)
                    .timeout(Duration::from_secs(20))
                    .output();
                    assert!(
                        output
                            .status
                            .success(),
                        "LC_ALL={all} LC_TIME={time} LANG={lang}: {output:?}"
                    );
                }
                return;
            };

            // Given
            let owner = CoreOwner::new(TimeLocale::from_environment(), &table::EXECUTOR, &event_dispatch::SINKS);
            let tests = test_core();
            let calendar = gmtime(0);

            // When: the role's environment changes, but the startup category does not.
            let globals = owner
                .mux_borrow()
                .globals();
            globals
                .global_environment()
                .borrow_mut()
                .set(b"LC_ALL", b"C", false);

            // Then
            assert_eq!(
                calendar.format_clock(
                    b"%B",
                    *owner
                        .format_borrow()
                        .time_locale()
                ),
                expected.as_bytes()
            );
            assert_eq!(
                calendar.format_clock(
                    b"%B",
                    *tests
                        .format_borrow()
                        .time_locale()
                ),
                b"January"
            );
        }
    }

    /// Given a role owner, when its explicit root is read twice, then the stable handle is unchanged.
    #[test]
    fn test_core_keeps_the_stable_owner_for_its_scope() {
        // Given
        let owner = test_core();
        let root = owner.shared_state();

        // When / Then
        assert_eq!(root.handle(), owner.handle());
        assert_eq!(root.handle(), owner.handle());
    }

    /// Given a non-owning cleanup token, when its last root owner drops, then it no longer upgrades.
    #[test]
    fn cleanup_is_unavailable_after_role_owner_shutdown() {
        // Given
        let owner = test_core();
        let cleanup = Arc::downgrade(&owner.shared_state());
        assert_eq!(
            cleanup
                .upgrade()
                .unwrap()
                .handle(),
            owner.handle()
        );

        // When
        drop(owner);

        // Then
        assert!(
            cleanup
                .upgrade()
                .is_none(),
            "cleanup kept a shutdown root alive"
        );
    }

    /// Given a role scope that unwinds, when a replacement root is created, then the former root was released.
    #[test]
    fn test_core_releases_its_root_during_unwind() {
        // Given
        let cleanup = RefCell::new(None);

        // When
        let unwind = catch_unwind(AssertUnwindSafe(|| {
            let owner = test_core();
            let token = Arc::downgrade(&owner.shared_state());
            assert_eq!(
                token
                    .upgrade()
                    .unwrap()
                    .handle(),
                owner.handle()
            );
            *cleanup.borrow_mut() = Some(token);
            panic!("finish fixture scope through unwind");
        }));

        // Then
        assert!(unwind.is_err());
        let cleanup = cleanup
            .into_inner()
            .expect("unwinding role created a cleanup token");
        assert!(
            cleanup
                .upgrade()
                .is_none(),
            "unwind retained its root"
        );

        let replacement = test_core();
        let replacement_root = Arc::downgrade(&replacement.shared_state())
            .upgrade()
            .expect("replacement root is live");
        assert_eq!(replacement_root.handle(), replacement.handle());
    }

    /// Given a role owner, when its root is shared, then both views keep its stable handle.
    #[test]
    fn shared_root_keeps_the_same_owner_handle() {
        // Given
        let owner = test_core();
        let expected = owner.handle();

        // When
        let root = owner.shared_state();

        // Then
        assert_eq!(root.handle(), expected);

        assert_eq!(owner.handle(), expected);
    }

    #[test]
    fn handle_is_copy_non_owning_and_stable_when_core_box_moves() {
        use std::ptr;
        assert_eq!(size_of::<Option<RootId>>(), size_of::<u64>());
        assert!(!needs_drop::<RootId>());

        let owner = Box::new(CoreState::new());
        let handle = owner.handle();
        let before = owner
            .mux_borrow()
            .with_registry_mut(ptr::from_mut);
        let moved_owner = owner;
        let after = moved_owner
            .mux_borrow()
            .with_registry_mut(ptr::from_mut);

        assert_eq!(before, after);
        assert_eq!(handle, moved_owner.handle());
    }

    #[cfg(debug_assertions)]
    #[test]
    fn shared_registry_access_rejects_nested_shared_access() {
        let core = CoreState::new();

        let panic = catch_unwind(AssertUnwindSafe(|| {
            core.mux_borrow()
                .with_registry(|_| {
                    core.mux_borrow()
                        .with_registry(|_| ())
                })
        }));

        assert!(panic.is_err());
    }

    #[cfg(debug_assertions)]
    #[test]
    fn shared_registry_access_rejects_nested_mutable_access() {
        let core = CoreState::new();

        let panic = catch_unwind(AssertUnwindSafe(|| {
            core.mux_borrow()
                .with_registry(|_| {
                    core.mux_borrow()
                        .with_registry_mut(|_| ())
                })
        }));

        assert!(panic.is_err());
    }

    #[cfg(debug_assertions)]
    #[test]
    fn mutable_registry_access_rejects_nested_shared_access() {
        let core = CoreState::new();

        let panic = catch_unwind(AssertUnwindSafe(|| {
            core.mux_borrow()
                .with_registry_mut(|_| {
                    core.mux_borrow()
                        .with_registry(|_| ())
                })
        }));

        assert!(panic.is_err());
    }

    /// Given a shared client borrow, another shared access to the same store is rejected.
    #[cfg(debug_assertions)]
    #[test]
    fn shared_client_access_rejects_nested_shared_access() {
        let core = CoreState::new();

        let panic = catch_unwind(AssertUnwindSafe(|| {
            core.client_borrow()
                .with_clients(|_| {
                    core.client_borrow()
                        .with_clients(|_| ())
                })
        }));

        assert!(panic.is_err());
    }

    /// Given a shared file borrow, another shared access to the same store is rejected.
    #[cfg(debug_assertions)]
    #[test]
    fn shared_client_file_access_rejects_nested_shared_access() {
        let core = CoreState::new();

        let panic = catch_unwind(AssertUnwindSafe(|| {
            core.client_borrow()
                .files()
                .with_registry(|_| {
                    core.client_borrow()
                        .files()
                        .with_registry(|_| ())
                })
        }));

        assert!(panic.is_err());
    }

    /// Given a shared format-job borrow, another shared access to the same store is rejected.
    #[cfg(debug_assertions)]
    #[test]
    fn shared_format_job_access_rejects_nested_shared_access() {
        let core = CoreState::new();

        let panic = catch_unwind(AssertUnwindSafe(|| {
            core.format_borrow()
                .jobs()
                .with_registry(|_| {
                    core.format_borrow()
                        .jobs()
                        .with_registry(|_| ())
                })
        }));

        assert!(panic.is_err());
    }

    /// Given separate model and client stores, the joint shared entry makes both usable together.
    #[test]
    fn joint_registry_and_client_access_borrows_both_stores() {
        let core = CoreState::new();

        let state = core
            .client_borrow()
            .with_registry_and_clients(|models, clients| {
                (models.next_session_id(), clients.has_active_clients())
            });

        assert_eq!(state, (0, false));
    }

    /// Joint access releases both stores, while an unregistered key does not invoke its reader.
    #[test]
    fn pane_process_access_uses_companion_storage_and_releases_borrows() {
        let core = CoreState::new();
        let mux = core.mux_borrow();
        let key = pane(1);
        assert_eq!(mux.with_pane_process(key, |_| panic!("unregistered process read")), None::<()>);
        mux.with_registry_and_pane_process_mut(|_, processes| {
            processes
                .register(key, PaneProcess::default(), PaneIo::default())
                .unwrap();
        });
        mux.with_pane_process_mut(key, |record| {
            record
                .process_mut()
                .set_pid(Some(42))
        })
        .unwrap();
        assert_eq!(
            mux.with_registry_and_pane_process(|_, processes| processes
                .get(key)
                .unwrap()
                .process()
                .pid()),
            Some(42)
        );
        assert_eq!(
            mux.with_pane_process(key, |record| record
                .process()
                .pid()),
            Some(Some(42))
        );
        let record = mux.with_registry_and_pane_process_mut(|_, processes| processes.take(key));
        drop(record);
        assert_eq!(
            mux.with_pane_process(key, |record| record
                .process()
                .pid()),
            None
        );
    }

    /// Shared and joint entries reject same-store reentry, including attempts to enter the model store again.
    #[cfg(debug_assertions)]
    #[test]
    fn pane_process_access_rejects_nested_access_to_either_joint_store() {
        let core = CoreState::new();
        let mux = core.mux_borrow();
        let key = pane(1);
        mux.with_registry_and_pane_process_mut(|_, processes| {
            processes
                .register(key, PaneProcess::default(), PaneIo::default())
                .unwrap();
        });
        assert!(
            catch_unwind(AssertUnwindSafe(|| {
                mux.with_pane_process(key, |_| mux.with_pane_process(key, |_| ()))
            }))
            .is_err()
        );
        assert!(
            catch_unwind(AssertUnwindSafe(|| {
                mux.with_pane_process(key, |_| mux.with_registry_and_pane_process_mut(|_, _| ()))
            }))
            .is_err()
        );
        assert!(
            catch_unwind(AssertUnwindSafe(|| {
                mux.with_registry_and_pane_process(|_, _| mux.with_registry(|_| ()))
            }))
            .is_err()
        );
        assert!(
            catch_unwind(AssertUnwindSafe(|| {
                mux.with_registry_and_pane_process_mut(|_, _| mux.with_pane_process(key, |_| ()))
            }))
            .is_err()
        );
    }

    mod input_registration {
        use soma_emulator::input::parser::input_parser::InputOwner;
        use soma_emulator::input::parser::input_parser_handle::InputParserHandle;

        use super::*;

        /// A lease has no destructor; store-wide shutdown alone frees a parser left registered at root teardown.
        #[test]
        fn lease_scope_exit_leaves_parser_for_store_wide_shutdown() {
            use soma_colour::colour_palette::ColourPalette;
            assert!(!needs_drop::<InputParserHandle>());
            let core = test_support::shared_core();
            let palette = Rc::new(RefCell::new(ColourPalette::default()));
            {
                let _lease = core
                    .server_borrow()
                    .with_input(None, |input| {
                        InputParserHandle::new(
                            input,
                            InputOwner::Screen {
                                palette: Some(Rc::clone(&palette)),
                            },
                        )
                    });
                assert_eq!(Rc::strong_count(&palette), 2);
            }
            assert_eq!(Rc::strong_count(&palette), 2);
            assert_eq!(Rc::strong_count(&palette), 2);
            drop(core);
            assert_eq!(Rc::strong_count(&palette), 1);
        }

        /// Given two parsers, when one dispatch accesses the other, then both remain registered.
        #[test]
        fn different_parsers_allow_nested_access() {
            // Given
            let core = test_core();
            let ui = core.ui_borrow();
            let server = core.server_borrow();
            let first = server.with_input(None, |input| InputParserHandle::new(input, InputOwner::default()));
            let second = server.with_input(None, |input| InputParserHandle::new(input, InputOwner::default()));
            let first_owner = InputDeadlineOwner::new(1).unwrap();
            let second_owner = InputDeadlineOwner::new(2).unwrap();

            // When / Then
            assert_eq!(
                ui.emulator()
                    .with_input_parser(first_owner, |_| ui
                        .emulator()
                        .with_input_parser(second_owner, |_| 42)),
                Some(Some(42))
            );
            assert_eq!(
                ui.emulator()
                    .with_input_parser(first_owner, |_| ()),
                Some(())
            );
            assert_eq!(
                ui.emulator()
                    .with_input_parser(second_owner, |_| ()),
                Some(())
            );
            server.with_input(None, |input| first.release(input));
            server.with_input(None, |input| second.release(input));
            assert_eq!(
                ui.emulator()
                    .with_input_parser(first_owner, |_| ()),
                None
            );
            assert_eq!(
                ui.emulator()
                    .with_input_parser(second_owner, |_| ()),
                None
            );
        }

        /// Given a live parser, when dispatch unwinds, then subsequent access still succeeds.
        #[test]
        fn dispatch_unwind_restores_parser_access() {
            // Given
            let core = test_core();
            let ui = core.ui_borrow();
            let parser = core
                .server_borrow()
                .with_input(None, |input| InputParserHandle::new(input, InputOwner::default()));
            let owner = InputDeadlineOwner::new(1).unwrap();

            // When
            let panic = catch_unwind(AssertUnwindSafe(|| {
                ui.emulator()
                    .with_input_parser(owner, |_| panic!("dispatch failed"));
            }));

            // Then
            assert!(panic.is_err());
            assert_eq!(
                ui.emulator()
                    .with_input_parser(owner, |_| 42),
                Some(42)
            );
            core.server_borrow()
                .with_input(None, |input| parser.release(input));
            assert_eq!(
                ui.emulator()
                    .with_input_parser(owner, |_| ()),
                None
            );
        }

        /// Given an active dispatch, when removal is attempted, then it panics without losing the parser.
        #[test]
        fn removal_during_dispatch_rejects_the_borrowed_parser() {
            // Given
            let core = test_core();
            let parser = core
                .server_borrow()
                .with_input(None, |input| InputParserHandle::new(input, InputOwner::default()));
            let owner = InputDeadlineOwner::new(1).unwrap();

            // When
            let panic = catch_unwind(AssertUnwindSafe(|| {
                core.ui_borrow()
                    .emulator()
                    .with_input_parser(owner, |_| {
                        core.server_borrow()
                            .with_input(None, |input| parser.release(input));
                    });
            }));

            // Then
            let message = panic.expect_err("removal during dispatch must panic");
            let message = message
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| {
                    message
                        .downcast_ref::<&str>()
                        .copied()
                });
            assert_eq!(message, Some("input parser already borrowed"));
            assert_eq!(
                core.ui_borrow()
                    .emulator()
                    .with_input_parser(owner, |_| ()),
                Some(())
            );
            // The consumed lease cannot be retried after this invariant violation; shutdown owns the retained parser.
            assert_eq!(
                core.ui_borrow()
                    .emulator()
                    .with_input_parser(owner, |_| ()),
                Some(())
            );
        }

        /// Given a live parser, when explicitly released, then its registration and both deadlines disappear.
        #[test]
        fn parser_release_retires_its_driver_state() {
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let core = test_core();
            let ui = core.ui_borrow();
            let parser = core
                .server_borrow()
                .with_input(None, |input| InputParserHandle::new(input, InputOwner::default()));
            ui.emulator()
                .with_input_parser(parser.owner(), |_| ())
                .expect("first parser is registered");
            let input = InputDeadlineOwner::new(1).unwrap();
            let deadline_owner = EmulatorTimerOwner::Parser(input);
            let kinds = [ParserTimer::Ground, ParserTimer::Request].map(EmulatorTimer::Parser);
            let timers = ui
                .emulator()
                .timers();
            for kind in kinds {
                timers.arm(deadline_owner, kind, order(1), Instant::now());
            }
            assert_eq!(
                ui.emulator()
                    .with_input_parser(input, |_| ()),
                Some(())
            );
            for kind in kinds {
                assert!(timers.is_armed(deadline_owner, kind), "parser deadline {kind:?} was not armed");
            }

            // When
            core.server_borrow()
                .with_input(None, |input| parser.release(input));

            // Then
            assert_eq!(
                ui.emulator()
                    .with_input_parser(input, |_| ()),
                None
            );
            for kind in kinds {
                assert!(!timers.is_armed(deadline_owner, kind), "parser deadline {kind:?} survived drop");
            }
        }
    }

    #[test]
    fn borrowed_root_removes_owner_deadlines_immediately() {
        use soma_runtime::runtime_startup;
        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = Box::new(CoreState::new());
        let timers = owner
            .client_borrow()
            .timers();
        let key = client(1);
        let now = Instant::now();

        timers.arm(key, ClientTimer::Status, order(1), now);
        timers.arm(key, ClientTimer::Message, order(2), now);
        assert!(timers.is_armed(key, ClientTimer::Status));
        assert!(timers.disarm(key, ClientTimer::Status));
        assert!(!timers.is_armed(key, ClientTimer::Status));
        assert_eq!(timers.remove_owner(key), 1);
        assert!(!timers.is_armed(key, ClientTimer::Message));
    }

    /// Timers of every role table pop in one `(due time, rank)` order, as a single table did,
    /// and a timer armed after the turn's cutoff waits for the next turn.
    #[test]
    fn role_timers_pop_across_tables_in_due_then_rank_order() {
        use std::os::unix::net::UnixStream;
        use std::time::Duration;

        use soma_resource::kind::Tty;
        use soma_runtime::runtime_startup;
        use soma_runtime::stream::blocking_fd_stream::BlockingFdStream;
        use soma_tty::tty_timer::{TtyTimer, TtyTimerOwner};

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = Box::new(CoreState::new());
        let (socket, _peer) = UnixStream::pair().unwrap();
        let stream = owner
            .mux_borrow()
            .streams()
            .io()
            .open::<Tty>(Box::new(BlockingFdStream::new(socket.into())));
        let terminal = TtyTimerOwner(stream.reference());
        let server = owner
            .server_borrow()
            .timers();
        let clients = owner
            .client_borrow()
            .timers();
        let tty = owner
            .client_borrow()
            .tty_timers();
        let now = Instant::now();
        let later = now + Duration::from_secs(1);

        // Ranks interleave the tables: equal due times go by rank, an earlier due time beats a lower rank.
        let rank_1 = clients.new_order();
        let rank_2 = tty.new_order();
        let rank_3 = clients.new_order();
        let rank_4 = tty.new_order();
        let rank_5 = server.new_order();
        let rank_6 = server.new_order();
        let rank_7 = server.new_order();
        let rank_8 = server.new_order();
        let rank_9 = server.new_order();
        let command = owner
            .command_borrow()
            .command_timers();
        let _command_wait = command.sleep(command.new_order(), later);
        owner
            .mux_borrow()
            .timers()
            .arm(MuxTimerOwner::AlertQueue, MuxTimer::AlertsDispatch, rank_6, later);
        let window: WindowKey = issued_key(1, 1);
        owner
            .ui_borrow()
            .timers()
            .arm(UiTimerOwner::Window(window), UiTimer::WindowOffset, rank_9, later);
        let monitor: MonitorKey = issued_key(1, 1);
        owner
            .events_borrow()
            .monitors()
            .timers()
            .arm(monitor, MonitorTimer::Subscriptions, rank_8, later);
        server.arm(ServerTimerOwner::Server, ServerTimer::Tidy, rank_7, now);
        clients.arm(client(1), ClientTimer::Status, rank_3, now);
        tty.arm(terminal, TtyTimer::Key, rank_2, now);
        owner
            .ui_borrow()
            .emulator()
            .timers()
            .arm(
                EmulatorTimerOwner::Parser(InputDeadlineOwner::new(1).unwrap()),
                EmulatorTimer::Parser(ParserTimer::Ground),
                rank_5,
                now,
            );
        clients.arm(client(1), ClientTimer::Message, rank_1, later);
        tty.arm(terminal, TtyTimer::Start, rank_4, later);
        assert_eq!(owner.next_timer_due(), Some(now));

        let cutoffs = owner.deadline_revision_cutoff();
        let mut popped = Vec::new();
        while let Some(due) = owner.pop_due(later, cutoffs) {
            popped.push(match due {
                RoleDue::Server(due) => format!("Server{:?}", due.kind),
                RoleDue::Emulator(due) => format!("{:?}", due.kind),
                RoleDue::Mux(due) => format!("{:?}", due.kind),
                RoleDue::Client(due) => format!("Client{:?}", due.kind),
                RoleDue::Monitor(due) => format!("Monitor{:?}", due.kind),
                RoleDue::Ui(due) => format!("Ui{:?}", due.kind),
                RoleDue::Tty(due) => format!("Tty{:?}", due.kind),
                RoleDue::Command(due) => format!("Command{:?}", due.kind),
            });
            if popped.len() == 1 {
                clients.arm(client(2), ClientTimer::Status, clients.new_order(), now);
            }
        }
        assert_eq!(
            popped,
            [
                "TtyKey",
                "ClientStatus",
                "Parser(Ground)",
                "ServerTidy",
                "ClientMessage",
                "TtyStart",
                "AlertsDispatch",
                "MonitorSubscriptions",
                "UiWindowOffset",
                "CommandWake"
            ]
        );

        // The timer armed during the turn is already due but belongs to the next one.
        assert_eq!(owner.next_timer_due(), Some(now));
        let Some(RoleDue::Client(due)) = owner.pop_due(later, owner.deadline_revision_cutoff()) else {
            panic!("the timer armed during the turn is due in the next one");
        };
        assert_eq!(due.owner, client(2));
        assert_eq!(owner.next_timer_due(), None);
    }

    #[test]
    fn late_shutdown_handle_has_no_owner_drop_work() {
        let handle = {
            let owner = Box::new(CoreState::new());
            owner.handle()
        };

        assert!(!needs_drop::<RootId>());
        let _late_handle = handle;
    }

    mod deferred_free_growth {
        use super::*;

        /// Given more entries than the first queue block, when drained, then FIFO and the frozen cutoff survive growth.
        #[test]
        fn growth_preserves_fifo_and_the_turn_boundary() {
            // Given
            let core = CoreState::new();
            for index in 1..=128 {
                core.mux_borrow()
                    .defer_free(DeferredFree::Client(client(index)));
            }
            let mut remaining = core.deferred_free_turn_cutoff(128);

            // When
            core.mux_borrow()
                .defer_free(DeferredFree::Pane(pane(1)));

            // Then
            for index in 1..=128 {
                assert_eq!(core.pop_deferred_free(&mut remaining), Some(DeferredFree::Client(client(index))));
            }
            assert_eq!(core.pop_deferred_free(&mut remaining), None);
            let mut next = core.deferred_free_turn_cutoff(128);
            assert_eq!(core.pop_deferred_free(&mut next), Some(DeferredFree::Pane(pane(1))));
            assert_eq!(core.pop_deferred_free(&mut next), None);
        }
    }

    #[test]
    fn deferred_free_cutoff_is_bounded_and_defers_new_entries() {
        let core = CoreState::new();
        core.mux_borrow()
            .defer_free(DeferredFree::Client(client(1)));
        core.mux_borrow()
            .defer_free(DeferredFree::Pane(pane(1)));
        core.mux_borrow()
            .defer_free(DeferredFree::Session(session(1)));

        let mut cutoff = core.deferred_free_turn_cutoff(1);
        assert_eq!(core.pop_deferred_free(&mut cutoff), Some(DeferredFree::Client(client(1))));
        core.mux_borrow()
            .defer_free(DeferredFree::Client(client(2)));
        assert_eq!(core.pop_deferred_free(&mut cutoff), None);

        let mut next_cutoff = core.deferred_free_turn_cutoff(64);
        assert_eq!(core.pop_deferred_free(&mut next_cutoff), Some(DeferredFree::Pane(pane(1))));
        assert_eq!(core.pop_deferred_free(&mut next_cutoff), Some(DeferredFree::Session(session(1))));
        assert_eq!(core.pop_deferred_free(&mut next_cutoff), Some(DeferredFree::Client(client(2))));
        assert_eq!(core.pop_deferred_free(&mut next_cutoff), None);
    }

    #[test]
    fn pending_queues_are_fifo_bounded_and_defer_reentrant_entries() {
        let core = CoreState::new();
        core.enqueue_file_done(file(1, 1));
        core.enqueue_file_done(file(2, 1));

        let mut cutoff = core.file_done_turn_cutoff(1);
        assert_eq!(core.pop_file_done(&mut cutoff), Some(file(1, 1)));
        core.enqueue_file_done(file(1, 2));
        assert_eq!(core.pop_file_done(&mut cutoff), None);

        let mut next_cutoff = core.file_done_turn_cutoff(64);
        assert_eq!(core.pop_file_done(&mut next_cutoff), Some(file(2, 1)));
        assert_eq!(core.pop_file_done(&mut next_cutoff), Some(file(1, 2)));
        assert_eq!(core.pop_file_done(&mut next_cutoff), None);
    }

    #[test]
    fn stale_pending_key_consumes_the_snapshotted_budget() {
        let core = CoreState::new();
        let stale = file(1, 1);
        let replacement = file(1, 2);
        core.enqueue_file_done(stale);

        let mut cutoff = core.file_done_turn_cutoff(1);
        assert_eq!(core.pop_file_done(&mut cutoff), Some(stale));
        core.enqueue_file_done(replacement);
        assert_eq!(core.pop_file_done(&mut cutoff), None);
        assert!(core.has_file_done());
    }

    #[test]
    fn cross_queue_reentry_waits_when_both_cutoffs_were_frozen_at_turn_start() {
        let core = CoreState::new();
        enqueue_format_start(&core, b"#(printf first)");

        let mut format_remaining = core.format_start_turn_cutoff(64);
        let mut file_remaining = core.file_done_turn_cutoff(64);
        assert!(
            core.pop_format_start(&mut format_remaining)
                .is_some()
        );
        core.enqueue_file_done(file(1, 1));

        assert_eq!(core.pop_file_done(&mut file_remaining), None);
        let mut next_file_remaining = core.file_done_turn_cutoff(64);
        assert_eq!(core.pop_file_done(&mut next_file_remaining), Some(file(1, 1)));
    }

    #[test]
    fn role_local_allocators_are_independent_and_preserve_identity() {
        let first = CoreState::new();
        let second = CoreState::new();
        enqueue_format_start(&first, b"#(printf first)");
        enqueue_format_start(&first, b"#(printf second)");
        enqueue_format_start(&second, b"#(printf first)");
        let jobs: Vec<_> = first
            .format_borrow()
            .jobs()
            .with_registry(|jobs| {
                jobs.format_job_keys_all()
                    .collect()
            });
        let mut first_cutoff = first.format_start_turn_cutoff(64);
        let first_request = first
            .pop_format_start(&mut first_cutoff)
            .unwrap();
        let next_request = first
            .pop_format_start(&mut first_cutoff)
            .unwrap();
        assert_eq!(first_request.job, jobs[0]);
        assert_eq!(next_request.job, jobs[1]);
        assert_ne!(first_request.id, next_request.id);
        let mut second_cutoff = second.format_start_turn_cutoff(64);
        assert_eq!(second.pop_format_start(&mut second_cutoff), Some(first_request));
    }

    struct WakeFlag(AtomicBool);

    impl Wake for WakeFlag {
        fn wake(self: Arc<Self>) {
            self.0
                .store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn successful_pending_enqueue_wakes_a_registered_driver_wait() {
        let core = CoreState::new();
        let flag = Arc::new(WakeFlag(AtomicBool::new(false)));
        let waker = Waker::from(flag.clone());
        let mut context = Context::from_waker(&waker);
        assert_eq!(core.poll_pending_work(&mut context), Poll::Pending);

        core.enqueue_file_done(file(1, 1));
        assert!(
            flag.0
                .load(Ordering::SeqCst)
        );
        assert_eq!(core.poll_pending_work(&mut context), Poll::Ready(()));
    }

    /// Root and mux enqueue paths commit to the same FIFO before waking the pending-work waiter.
    #[test]
    fn deferred_free_segments_share_the_fifo_and_role_waker() {
        let core = CoreState::new();
        let flag = Arc::new(WakeFlag(AtomicBool::new(false)));
        let waker = Waker::from(flag.clone());
        let mut context = Context::from_waker(&waker);
        for deferred in [DeferredFree::Session(session(1)), DeferredFree::Pane(pane(1))] {
            assert_eq!(core.poll_pending_work(&mut context), Poll::Pending);
            core.mux_borrow()
                .defer_free(deferred);
            assert!(
                flag.0
                    .load(Ordering::SeqCst)
            );
            core.mux_borrow()
                .defer_free(DeferredFree::Client(client(1)));
            let mut cutoff = core.deferred_free_turn_cutoff(64);
            assert_eq!(cutoff, 2);
            assert_eq!(core.pop_deferred_free(&mut cutoff), Some(deferred));
            assert_eq!(core.pop_deferred_free(&mut cutoff), Some(DeferredFree::Client(client(1))));
            assert_eq!(core.pop_deferred_free(&mut cutoff), None);
            flag.0
                .store(false, Ordering::SeqCst);
        }
    }

    #[test]
    fn format_start_admission_and_shutdown_use_the_role_waker() {
        let core = CoreState::new();
        let flag = Arc::new(WakeFlag(AtomicBool::new(false)));
        let waker = Waker::from(flag.clone());
        let mut context = Context::from_waker(&waker);
        assert_eq!(core.poll_pending_work(&mut context), Poll::Pending);

        enqueue_format_start(&core, b"#(printf first)");
        let job = core
            .format_borrow()
            .jobs()
            .with_registry(|jobs| {
                jobs.format_job_keys_all()
                    .next()
                    .unwrap()
            });
        assert!(
            flag.0
                .load(Ordering::SeqCst)
        );
        assert_eq!(core.poll_pending_work(&mut context), Poll::Ready(()));
        core.begin_shutdown();
        assert!(
            core.pending_work
                .is_shutting_down()
        );
        enqueue_format_start(&core, b"#(printf rejected)");
        let mut cutoff = core.format_start_turn_cutoff(64);
        let request = core
            .pop_format_start(&mut cutoff)
            .unwrap();
        assert_eq!(request.job, job);
        assert!(
            core.format_borrow()
                .jobs()
                .with_registry(|jobs| {
                    jobs.prepare_start(job, request.id)
                        .is_some()
                })
        );
        assert_eq!(core.pop_format_start(&mut cutoff), None);

        flag.0
            .store(false, Ordering::SeqCst);
        assert_eq!(core.poll_pending_work(&mut context), Poll::Pending);
        enqueue_format_start(&core, b"#(printf still-rejected)");
        assert_eq!(
            core.format_borrow()
                .jobs()
                .with_registry(|jobs| jobs
                    .format_job_keys_all()
                    .count()),
            1
        );
        assert!(
            !flag
                .0
                .load(Ordering::SeqCst)
        );
        assert!(!core.has_format_start());
        core.begin_shutdown();
        assert!(
            flag.0
                .load(Ordering::SeqCst)
        );
    }

    #[test]
    fn replacing_width_overrides_does_not_clear_character_identities() {
        use soma_text::utf8::utf8_char::Utf8Char;

        let core = test_core();
        let characters = core
            .format_borrow()
            .characters();
        let grin = Utf8Char::from_parts("😀".as_bytes(), 2);
        let (status, packed) = characters.pack_or_blank(&grin);
        assert_eq!(status, Utf8DecodeStatus::UTF8_DONE);
        core.mux_borrow()
            .widths()
            .replace_overrides(BTreeMap::from([(u32::from(b'a'), 2)]));
        assert_eq!(
            core.mux_borrow()
                .widths()
                .lookup(u32::from(b'a')),
            (2, true)
        );
        assert_eq!(
            characters
                .unpack(packed)
                .as_bytes(),
            grin.as_bytes()
        );
    }

    #[test]
    fn cloned_handle_keeps_character_identities() {
        use soma_text::utf8::utf8_char::Utf8Char;

        let core = test_core();
        let characters = Rc::clone(
            core.format_borrow()
                .characters(),
        );
        let widths = Rc::clone(
            core.mux_borrow()
                .widths(),
        );
        let grin = Utf8Char::from_parts("😀".as_bytes(), 2);
        let (status, packed) = characters.pack_or_blank(&grin);
        assert_eq!(status, Utf8DecodeStatus::UTF8_DONE);
        widths.replace_overrides(BTreeMap::from([(0x1f600, 1)]));
        drop(core);
        assert_eq!(
            characters
                .unpack(packed)
                .as_bytes(),
            grin.as_bytes()
        );
        assert_eq!(characters.pack_or_blank(&grin), (status, packed));
        assert_eq!(widths.lookup(0x1f600), (1, true));
    }

    mod window_ui {
        #[cfg(debug_assertions)]
        use std::panic::{AssertUnwindSafe, catch_unwind};

        use soma_id::model_key::WindowKey;

        use super::CoreState;
        use crate::test_fixtures::issued_key;

        /// Companion records follow externally issued generations and can be registered again after retirement.
        #[test]
        fn registration_access_and_retirement_round_trip() {
            use soma_cell::border::BoxLines;
            use soma_cell::geometry::{Point, Size};
            use soma_id::resolved_target::ResolvedTarget;
            use soma_server::window_menu;
            use soma_ui::overlay::menu::{Menu, MenuDisplayOptions, MenuFlags};

            use crate::test_fixtures;
            use crate::test_fixtures::clients;

            let core = CoreState::new();
            let ui = core.ui_borrow();
            let key = issued_key::<WindowKey>(1, 1);
            let other_generation = issued_key::<WindowKey>(1, 2);
            assert_eq!(ui.with_window_ui(key, |_| ()), None);
            assert_eq!(ui.with_window_ui_mut(key, |_| ()), None);

            assert_eq!(
                test_fixtures::window(
                    &core,
                    Size {
                        width: 80,
                        height: 24
                    }
                ),
                key
            );
            assert_eq!(ui.with_window_ui(key, |_| ()), Some(()));
            let client = clients::register_test_client(&core, b"menu-position");
            let target = ResolvedTarget {
                window: Some(key),
                ..ResolvedTarget::ZEROED
            };
            assert_eq!(
                window_menu::display_menu(
                    core.server_borrow(),
                    Menu::new(
                        core.mux_borrow()
                            .widths(),
                        b"menu"
                    ),
                    client,
                    MenuDisplayOptions {
                        flags: MenuFlags::empty(),
                        starting_choice: -1,
                        event: None,
                        position: Point {
                            x: 3,
                            y: 4
                        },
                        lines: BoxLines::BOX_LINES_SINGLE,
                        styles: [None; 3],
                        target: Some(&target),
                        callback: None,
                    }
                ),
                Some(())
            );
            assert_eq!(
                ui.with_window_ui(key, |ui| ui.menu_last()),
                Some(Point {
                    x: 3,
                    y: 4
                })
            );
            assert_eq!(ui.with_window_ui(other_generation, |_| ()), None);
            assert_eq!(ui.with_window_ui_mut(other_generation, |_| ()), None);
            drop(
                ui.windows()
                    .take(other_generation),
            );
            assert_eq!(ui.with_window_ui(key, |_| ()), Some(()));

            drop(
                ui.windows()
                    .take(key),
            );
            assert_eq!(ui.with_window_ui(key, |_| ()), None);
            ui.windows()
                .register(key);
            assert_eq!(ui.with_window_ui(key, |ui| ui.menu_last()), Some(Point::default()));
        }

        #[cfg(debug_assertions)]
        #[test]
        fn shared_window_ui_access_rejects_nested_shared_access() {
            let core = CoreState::new();
            let ui = core.ui_borrow();
            let key = issued_key::<WindowKey>(1, 1);
            ui.windows()
                .register(key);

            let panic =
                catch_unwind(AssertUnwindSafe(|| ui.with_window_ui(key, |_| ui.with_window_ui(key, |_| ()))));

            assert!(panic.is_err());
        }

        #[cfg(debug_assertions)]
        #[test]
        fn shared_window_ui_access_rejects_nested_mutable_access() {
            let core = CoreState::new();
            let ui = core.ui_borrow();
            let key = issued_key::<WindowKey>(1, 1);
            ui.windows()
                .register(key);

            let panic = catch_unwind(AssertUnwindSafe(|| {
                ui.with_window_ui(key, |_| ui.with_window_ui_mut(key, |_| ()))
            }));

            assert!(panic.is_err());
        }

        #[cfg(debug_assertions)]
        #[test]
        fn mutable_window_ui_access_rejects_nested_shared_access() {
            let core = CoreState::new();
            let ui = core.ui_borrow();
            let key = issued_key::<WindowKey>(1, 1);
            ui.windows()
                .register(key);

            let panic = catch_unwind(AssertUnwindSafe(|| {
                ui.with_window_ui_mut(key, |_| ui.with_window_ui(key, |_| ()))
            }));

            assert!(panic.is_err());
        }

        /// Menu removal and record retirement leave no live menu and allow repeated cleanup.
        #[test]
        fn menu_teardown_allows_cancel_to_reenter_ui_and_models() {
            use soma_cell::border::BoxLines;
            use soma_cell::geometry::{Point, Size};
            use soma_id::resolved_target::ResolvedTarget;
            use soma_mux::window::windows::Windows;
            use soma_server::window_menu;
            use soma_ui::overlay::menu;
            use soma_ui::overlay::menu::{Menu, MenuDisplayOptions, MenuFlags};

            use crate::core::test_support::test_core;
            use crate::test_fixtures;
            use crate::test_fixtures::clients::register_test_client;

            for retire_record in [false, true] {
                let core = test_core();
                let mux = core.mux_borrow();
                let size = Size {
                    width: 80,
                    height: 24,
                };
                let key = test_fixtures::window(&core, size);
                {
                    let ui = core.ui_borrow();
                    assert!(
                        !ui.with_window_ui(key, |ui| ui
                            .menu()
                            .is_some())
                            .unwrap_or(false)
                    );
                    assert!(!menu::resize_window_menu(ui, key, size));
                    let client = register_test_client(&core, b"window-ui-cancel");
                    let target = ResolvedTarget {
                        window: Some(key),
                        ..ResolvedTarget::ZEROED
                    };
                    assert_eq!(
                        window_menu::display_menu(
                            core.server_borrow(),
                            Menu::new(mux.widths(), b"menu"),
                            client,
                            MenuDisplayOptions {
                                flags: MenuFlags::empty(),
                                starting_choice: -1,
                                event: None,
                                position: Point {
                                    x: 6,
                                    y: 7
                                },
                                lines: BoxLines::BOX_LINES_SINGLE,
                                styles: [None; 3],
                                target: Some(&target),
                                callback: None,
                            },
                        ),
                        Some(())
                    );
                    assert!(
                        ui.with_window_ui(key, |ui| ui
                            .menu()
                            .is_some())
                            .unwrap_or(false)
                    );
                    assert!(menu::resize_window_menu(
                        ui,
                        key,
                        Size {
                            width: 8,
                            height: 2
                        }
                    ));
                    if retire_record {
                        let windows = Windows::new(mux);
                        windows.prepare_destroy(key);
                        // Storage is reclaimable only once the window is marked destroyed, as when its last
                        // reference goes.
                        mux.with_registry_mut(|registry| {
                            registry
                                .window_mut(key)
                                .unwrap()
                                .mark_destroyed();
                        });
                        let owner = windows
                            .reclaim_window_storage(key)
                            .unwrap();
                        drop(
                            ui.windows()
                                .take(key),
                        );
                        drop(owner);
                    } else {
                        menu::take_menu(ui, key);
                    }

                    assert_eq!(
                        ui.with_window_ui(key, |ui| ui
                            .menu()
                            .is_some()),
                        if retire_record { None } else { Some(false) }
                    );
                    mux.with_registry(|registry| {
                        assert_eq!(
                            registry
                                .window_storage(key)
                                .is_some(),
                            !retire_record
                        );
                    });
                    assert!(
                        !ui.with_window_ui(key, |ui| ui
                            .menu()
                            .is_some())
                            .unwrap_or(false)
                    );
                    assert!(!menu::resize_window_menu(ui, key, size));
                    menu::take_menu(ui, key);
                    drop(
                        ui.windows()
                            .take(key),
                    );
                }
                drop(core);
            }
        }
    }
}
