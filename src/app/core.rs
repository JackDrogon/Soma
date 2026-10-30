use std::cell::{Cell, OnceCell, RefCell, RefMut};
use std::num::NonZeroU64;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll};

use bstr::BString;
use tokio::time::Instant;

use crate::app::role::client::ClientRole;
use crate::buffer::BufferState;
use crate::client::ClientBorrow;
use crate::client::client_state::ClientState;
use crate::client::file::client_file_owners::ClientFileOwners;
use crate::command::file_operations::FileOperations;
use crate::command::flow::run_shell::run_shell_store::RunShellStore;
use crate::command::flow::source_file::SourceFiles;
use crate::command::interaction::copy_jobs::CopyJobs;
use crate::command::queue::CommandState;
use crate::config::ConfigState;
use crate::config::config_globals::ConfigGlobals;
use crate::config::options::OptionOwner;
use crate::control::ControlStore;
use crate::deadline::DeadlineState;
use crate::deadline::{Deadlines, DueDeadline};
use crate::emulator::PaneScreenStore;
use crate::emulator::emulator_state::EmulatorState;
use crate::emulator::hyperlinks::HyperlinkStore;
use crate::emulator::style_links::StyleHyperlinkStore;
use crate::events::event_dispatch_state::EventDispatchState;
use crate::events::event_monitor_state::EventMonitorState;
use crate::format::FormatStartRequest;
use crate::format::format_start_state::FormatStartState;
use crate::format::jobs::format_job_store::FormatJobStore;
use crate::kernel::model_key::ClientFileKey;
use crate::kernel::{DeferredFree, RootId};
use crate::mux::MuxBorrow;
use crate::mux::mux_state::MuxState;
use crate::mux::options::{OptionView, OptionViews};
use crate::platform::TimeLocale;
use crate::platform::account::HomeDirectory;
use crate::platform::text_diagnostics::LoggedCharacterTable;
use crate::process::JobRequest;
use crate::process::process_state::ProcessState;
use crate::queue::{QueueStore, WaitState};
use crate::runtime::deferred_frees::DeferredFrees;
use crate::runtime::pending_work::PendingWork;
use crate::runtime::{DeadlineRevision, TurnClock};
use crate::server::server_state::ServerState;
use crate::text::width::WidthTable;
use crate::tty::tty_state::TtyState;
use crate::ui::UiBorrow;
use crate::ui::client_view_store::ClientViewStore;
use crate::ui::mode::list::tree_continuations::TreeContinuations;
use crate::ui::pane_ui_state::PaneUiState;
use crate::ui::prompt::history::PromptHistory;
use crate::ui::status::MessageLog;
use crate::ui::window_ui_state::WindowUiState;
use jiff::Timestamp;

/// Composition root for the synchronous state of one client or server process role.
///
/// Owns the model registry, presentation companions, options, environment, deadlines and deferred work; this replaces
/// role-global state such as the options and environment in upstream `tmux.c`.
/// `CoreOwner` shares it through `Arc`, but its cells and `Rc` values keep it on the role thread.
/// The driver waits outside domain borrows, then dispatches ordinary synchronous calls against
/// this root. Fused endpoints live with their model owners, while task supervision and other
/// transport roots live in the driver's I/O state. Registry borrows must end before reentrant
/// callbacks or owner destruction; queued frees are reclaimed at turn boundaries.
pub(crate) struct CoreState {
    handle: RootId,
    time_locale: TimeLocale,
    // Registration metadata has no drop effects and precedes model and event owners.
    hook_monitors: crate::events::hooks::HookMonitorRegistry,
    // Declared before model stores so residual menu cancellation still sees window/pane owners.
    // Preserve the pre-split observable order: menu cancellation before pane teardown.
    window_ui: WindowUiState,
    // Process/IO owners release before model owners: pinned bare-drop order closes endpoints first.
    process: ProcessState,
    // Preserve the former ModelRegistry field drop order:
    // mux owners -> pane presentation -> clients -> monitors -> run-shell -> files -> format jobs.
    mux: MuxState,
    // Screen handles follow model owners; weak parser cleanup cannot upgrade a dying root.
    screens: PaneScreenStore,
    // Preserve pinned bare-drop order: endpoint close -> mode state -> prompt captures -> parser entity.
    // Bare drop runs no prompt `on_free`; owners release prompts explicitly before shutdown disposal.
    pane_ui: PaneUiState,
    // Protocol endpoints must be released before client peer/identified descriptor owners on shutdown.
    controls: ControlStore,
    clients: ClientState,
    // Presentation follows client terminal/input destruction, including whole-root disposal.
    client_views: ClientViewStore,
    monitors: EventMonitorState,
    // Delayed requests still drop after monitor owners and before file owners, not with queue state.
    run_shells: RunShellStore,
    // Captured business owners precede file records, matching terminal callback destruction.
    file_operations: FileOperations,
    files: ClientFileOwners,
    // Cached jobs still drop after file owners and before deadlines, not with pending starts.
    format_jobs: FormatJobStore,
    deadlines: DeadlineState,
    // Parser entities still drop after deadlines and before deferred work; shared style/link owners stay later.
    emulator: EmulatorState,
    deferred_free: DeferredFrees<DeferredFree>,
    // Keep the start FIFO before the pending-work waker; its former later issuer has no Drop.
    format_start: FormatStartState,
    pending_work: PendingWork,
    next_mode_instance: Cell<u64>,
    server: ServerState,
    // The turn sample has no drop effects; keep it beside the server's former clock owner.
    turn_clock: TurnClock,
    // Keep global options and environment after server state and clock, before startup/path/client owners.
    config_globals: ConfigGlobals,
    start_time: Cell<Timestamp>,
    socket_path: RefCell<BString>,
    home: HomeDirectory,
    client_role: OnceCell<ClientRole>,
    buffers: BufferState,
    config: ConfigState,
    key_bindings: crate::config::key_bindings::KeyBindings,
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
    // Preserve queue items -> list groups (inside QueueStore) -> if-shell completions -> continuation owners.
    queue_store: QueueStore,
    command_state: CommandState,
    // Former queue captures stay after item storage and before history. Shutdown only drops owners.
    source_files: SourceFiles,
    copy_jobs: CopyJobs,
    tree_continuations: TreeContinuations,
    // Owned message bytes only; nothing captures it, so its drop position is free.
    message_log: MessageLog,
    // Keep history last, after all presentation and command owners have released their captures.
    prompt_history: PromptHistory,
}

impl CoreState {
    /// Lends live command inputs (server bundle plus command-owned stores) without borrowing cells.
    pub(crate) fn command_borrow(&self) -> crate::command::CommandBorrow<'_> {
        crate::command::CommandBorrow::new(
            self.server_borrow(),
            &self.run_shells,
            &self.file_operations,
            &self.command_state,
            &self.source_files,
            &self.copy_jobs,
            &self.tree_continuations,
        )
    }

    /// Lends live server inputs without borrowing cells, sampling options or retaining owners.
    pub(crate) fn server_borrow(&self) -> crate::server::ServerBorrow<'_> {
        crate::server::ServerBorrow::new(self.ui_borrow(), &self.controls, &self.wait_for, &self.server)
    }

    /// Lends presentation stores and lower-context packs without borrowing cells or sampling policy.
    pub(crate) fn ui_borrow(&self) -> UiBorrow<'_> {
        UiBorrow::new(crate::ui::UiBorrowInit {
            events: self.events_borrow(),
            panes: &self.pane_ui,
            windows: &self.window_ui,
            views: &self.client_views,
            history: &self.prompt_history,
            message_log: &self.message_log,
            emulator: &self.emulator,
            hyperlinks: &self.hyperlink_store,
            next_mode_instance: &self.next_mode_instance,
        })
    }

    /// Lends live mux data without borrowing stores, sampling options or retaining owners.
    pub(crate) fn mux_borrow(&self) -> MuxBorrow<'_> {
        MuxBorrow::new(crate::mux::MuxBorrowInit {
            mux: &self.mux,
            process: &self.process,
            deadlines: &self.deadlines,
            globals: &self.config_globals,
            screens: &self.screens,
            widths: &self.widths,
            deferred_frees: &self.deferred_free,
            pending_work: &self.pending_work,
        })
    }

    /// Lends live formatter state without taking cell borrows or retaining additional owners.
    pub(crate) fn format_borrow(&self) -> crate::format::FormatBorrow<'_> {
        crate::format::FormatBorrow::new(crate::format::format_borrow::FormatBorrowInit {
            clients: self.client_borrow(),
            jobs: &self.format_jobs,
            starts: &self.format_start,
            buffers: &self.buffers,
            time_locale: &self.time_locale,
            start_time: &self.start_time,
            socket_path: &self.socket_path,
            style_links: &self.style_hyperlinks,
            presentation: &self.pane_ui,
        })
    }

    /// Builds an unshared, empty root with POSIX time formatting and initial identity sequences.
    /// Does not install a client role, runtime, signal receivers or process environment snapshot.
    pub(crate) fn new() -> Self {
        let widths = Rc::new(WidthTable::default());
        let characters = Rc::new(LoggedCharacterTable::default());
        let hyperlink_store = Rc::new(RefCell::new(HyperlinkStore::new(Rc::clone(&widths))));
        let style_hyperlinks = StyleHyperlinkStore::with_store(Rc::clone(&hyperlink_store));
        Self {
            handle: Self::allocate_root_id(),
            time_locale: TimeLocale::POSIX,
            hook_monitors: crate::events::hooks::HookMonitorRegistry::default(),
            window_ui: WindowUiState::new(),
            process: ProcessState::new(),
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
            deadlines: DeadlineState::new(),
            emulator: EmulatorState::new(crate::mux::emulator_settings::default_emulator_settings()),
            deferred_free: DeferredFrees::default(),
            format_start: FormatStartState::new(),
            pending_work: PendingWork::default(),
            next_mode_instance: Cell::new(1),
            server: ServerState::new(),
            turn_clock: TurnClock::default(),
            config_globals: ConfigGlobals::new(),
            start_time: Cell::new(Timestamp::UNIX_EPOCH),
            socket_path: RefCell::new(BString::default()),
            home: HomeDirectory::default(),
            client_role: OnceCell::new(),
            buffers: BufferState::default(),
            config: ConfigState::new(),
            key_bindings: crate::config::key_bindings::KeyBindings::new(),
            tty: TtyState::new(),
            event_dispatch: EventDispatchState::new(),
            wait_for: WaitState::new(),
            widths,
            characters,
            style_hyperlinks,
            hyperlink_store,
            queue_store: QueueStore::new(),
            command_state: CommandState::new(),
            source_files: SourceFiles::default(),
            copy_jobs: CopyJobs::default(),
            tree_continuations: TreeContinuations::default(),
            message_log: MessageLog::new(),
            prompt_history: PromptHistory::new(),
        }
    }

    /// Mints a process-wide root identity; reaching zero after serial wrap is a fatal exhaustion.
    fn allocate_root_id() -> RootId {
        static NEXT: AtomicU64 = AtomicU64::new(1);

        let raw = NEXT.fetch_add(1, Ordering::Relaxed);
        let Some(id) = NonZeroU64::new(raw) else {
            crate::fatalx!("role root identity exhausted");
        };
        RootId::from_raw(id)
    }

    /// Fixes the startup locale before sharing the new role root with role tasks.
    #[allow(clippy::arc_with_non_send_sync)]
    pub(super) fn shared_with_time_locale(time_locale: TimeLocale) -> Arc<Self> {
        let mut state = Self::new();
        state.time_locale = time_locale;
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
            crate::events::hooks::release_hook_monitor(
                self.events_borrow(),
                crate::config::option_monitor::OptionMonitor::new(key),
            );
        }
        // Captured payloads drop outside the registry borrow while the owner is strong.
        let registry = self
            .event_dispatch
            .with_registry_mut(std::mem::take);
        drop(registry);
    }

    /// This root's process-unique identity, recorded by deadlines and clients so they can name their owner
    /// without holding a reference to it.
    pub(crate) fn handle(&self) -> RootId {
        self.handle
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

    /// Lends the role's per-turn wall-clock sample; the server samples it at the start of each turn.
    pub(crate) fn turn_clock(&self) -> &TurnClock {
        &self.turn_clock
    }

    /// Assembles live monitor inputs without borrowing any of their stores.
    pub(crate) fn monitor_borrow(&self) -> crate::events::monitor::MonitorBorrow<'_> {
        crate::events::monitor::MonitorBorrow::new(self.format_borrow(), &self.monitors)
    }

    /// Lends live event state and lower-layer packs without acquiring any store guards.
    pub(crate) fn events_borrow(&self) -> crate::events::EventsBorrow<'_> {
        crate::events::EventsBorrow::new(self.monitor_borrow(), &self.event_dispatch, &self.hook_monitors)
    }

    /// Lends control-mode state; process and deadline data stay in the lower mux pack.
    pub(crate) fn control_borrow(&self) -> crate::control::ControlBorrow<'_> {
        crate::control::ControlBorrow::new(self.events_borrow(), &self.controls)
    }

    /// Assembles live client inputs without sampling configuration or taking store guards.
    pub(crate) fn client_borrow(&self) -> ClientBorrow<'_> {
        ClientBorrow::new(crate::client::ClientBorrowInit {
            mux: self.mux_borrow(),
            clients: &self.clients,
            files: &self.files,
            queue: &self.queue_store,
            bindings: &self.key_bindings,
            characters: &self.characters,
            config: &self.config,
            tty: &self.tty,
            clock: &self.turn_clock,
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

    /// Freezes the set of revisions eligible for one bounded driver turn.
    pub(crate) fn deadline_revision_cutoff(&self) -> DeadlineRevision {
        self.deadlines
            .records()
            .borrow()
            .revision_cutoff()
    }

    /// Removes one eligible deadline without carrying the table borrow into dispatch.
    pub(crate) fn pop_due(&self, now: Instant, cutoff: DeadlineRevision) -> Option<DueDeadline> {
        self.deadlines
            .records()
            .borrow_mut()
            .pop_due(now, cutoff)
    }

    /// Borrows the role's deadline table mutably, for the driver to poll the next expiry; the borrow must end
    /// before any deadline callback runs.
    pub(super) fn deadlines_mut(&self) -> RefMut<'_, Deadlines> {
        self.deadlines
            .records()
            .borrow_mut()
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
        self.process
            .job_requests()
            .borrow()
            .turn_cutoff(budget)
    }

    /// Transfers one eligible FIFO job operation to the driver, or `None` for an empty or exhausted turn.
    pub(super) fn pop_job_request(&self, remaining: &mut usize) -> Option<JobRequest> {
        self.process
            .job_requests()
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
        self.process
            .job_requests()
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
    use crate::app::CoreOwner;

    /// A shared production root without a role owner's orderly-shutdown guard.
    pub(crate) fn shared_core() -> Arc<CoreState> {
        CoreState::shared_with_time_locale(TimeLocale::POSIX)
    }

    /// A role owner with the POSIX time locale, as a test's root.
    pub(crate) fn test_core() -> CoreOwner {
        CoreOwner::new(TimeLocale::POSIX)
    }

    /// Runs one short exclusive monitor-registry inspection; production goes through `MonitorRef`.
    pub(crate) fn with_monitors_mut<R>(
        core: &CoreState,
        f: impl FnOnce(
            &mut crate::kernel::slots::SlotMap<
                crate::kernel::model_key::MonitorKey,
                crate::events::monitor::MonitorSet,
            >,
        ) -> R,
    ) -> R {
        let state = core
            .monitor_borrow()
            .monitors();
        let mut monitors = crate::events::test_support::event_monitor_state::registry(state).borrow_mut();
        f(&mut monitors)
    }
}

#[cfg(test)]
mod tests {
    use crate::app::CoreOwner;
    use std::collections::BTreeMap;
    use std::mem::{needs_drop, size_of};
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::task::{Context, Wake, Waker};

    use crate::deadline::{DeadlineKind, DeadlineOwner, InputDeadlineOwner};
    use crate::format::StartRequestId;
    use crate::format::test_support::format_start_state::{self, PendingEnqueueError};
    use crate::format::test_support::start_request_id;
    use crate::kernel::model_key::{ClientKey, FormatJobKey, PaneKey, SessionKey};
    use crate::process::PaneProcessRecord;
    use crate::runtime::DeadlineDispatchOrder;
    use crate::ui::test_support as U;

    use super::test_support::test_core;
    use super::*;

    fn enqueue_format_start(
        core: &CoreState,
        job: FormatJobKey,
    ) -> std::result::Result<StartRequestId, PendingEnqueueError> {
        let input = core.format_borrow();
        format_start_state::try_enqueue(input.starts(), job, input.pending())
    }

    mod menu_lifecycle {
        use super::*;
        use crate::app::test_support::{install_menu, install_prompt_callbacks_witness, window_with_pane};
        use crate::kernel::key::Key;

        #[test]
        fn dropping_the_root_with_a_live_menu_cancels_before_pane_prompt_drop_without_a_live_root() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let core = test_core();
            let (window, pane) = window_with_pane(&core);
            let root = Arc::downgrade(&core.shared_state());
            let log = Rc::new(RefCell::new(Vec::new()));
            let prompt_log = Rc::clone(&log);
            // Bare root drop runs no prompt `on_free`; the prompt's capture release marks its drop.
            let callbacks = crate::app::test_support::prompt_release_witness(move || {
                prompt_log
                    .borrow_mut()
                    .push("pane-prompt-dropped");
            });
            let prompt_alive = install_prompt_callbacks_witness(&core, pane, callbacks);
            let cancel_prompt = prompt_alive.clone();
            let cancel_root = root.clone();
            let cancel_log = Rc::clone(&log);
            install_menu(
                &core,
                window,
                Box::new(move |supplied_server, index, key| {
                    assert!(supplied_server.is_none());
                    assert_eq!((index, key), (u32::MAX, Key::NONE));
                    cancel_log
                        .borrow_mut()
                        .push("menu-cancel");
                    assert!(
                        cancel_root
                            .upgrade()
                            .is_none()
                    );
                    cancel_log
                        .borrow_mut()
                        .push("root-unavailable");
                    assert!(
                        cancel_prompt
                            .upgrade()
                            .is_some()
                    );
                    cancel_log
                        .borrow_mut()
                        .push("pane-prompt-still-owned");
                }),
            );
            assert!(
                log.borrow()
                    .is_empty()
            );
            assert!(
                root.upgrade()
                    .is_some()
            );

            drop(core);

            assert_eq!(
                *log.borrow(),
                ["menu-cancel", "root-unavailable", "pane-prompt-still-owned", "pane-prompt-dropped"]
            );
            assert!(
                root.upgrade()
                    .is_none()
            );
            assert!(
                prompt_alive
                    .upgrade()
                    .is_none()
            );
        }
    }

    mod teardown_order {
        use super::*;
        use crate::app::test_support::pane;
        use crate::emulator::input::{InputOwner, InputParserHandle};
        use crate::emulator::screen::Screen;
        use crate::kernel::colour::ColourPalette;
        use crate::kernel::geometry::Size;
        use crate::runtime::NativeEndpoint;
        use crate::ui::mode::Modes;
        use crate::ui::mode::test_support::{TestMode, install_mode_screen};
        use crate::ui::prompt::options::PromptOptions;
        use crate::ui::prompt::{Prompt, PromptKind};
        use std::io::{ErrorKind, Read};
        use std::os::unix::net::UnixStream;

        /// Given a live pane with endpoints, parser, mode and prompt, when the last root drops directly,
        /// then endpoints and mode state precede the prompt while the parser outlives it without a live root.
        /// Bare root drop disposes the prompt without running `on_free`; its captures are released in order.
        #[test]
        fn bare_root_drop_closes_endpoints_and_drops_mode_before_prompt_but_retains_parser() {
            // Given
            let owner = test_core();
            let root = owner.shared_state();
            drop(owner);
            let key = pane(&root, Size::default());
            let log = Rc::new(RefCell::new(Vec::new()));
            let cleanup = Arc::downgrade(&root);
            let (pty, mut pty_peer) = UnixStream::pair().unwrap();
            let (pipe, mut pipe_peer) = UnixStream::pair().unwrap();
            for peer in [&mut pty_peer, &mut pipe_peer] {
                peer.set_nonblocking(true)
                    .unwrap();
                assert_eq!(
                    peer.read(&mut [0])
                        .unwrap_err()
                        .kind(),
                    ErrorKind::WouldBlock
                );
            }
            // A screen parser's palette is an existing external lifetime witness. No input is dispatched;
            // a Pane parser has no independently observable lifetime once the weak root stops upgrading.
            let palette = Rc::new(RefCell::new(ColourPalette::default()));
            let parser_lifetime = Rc::downgrade(&palette);
            let parser = root
                .server_borrow()
                .with_input(None, |input| {
                    InputParserHandle::new(
                        input,
                        InputOwner::Screen {
                            palette: Some(palette),
                        },
                    )
                });
            let input = parser.owner();
            {
                let ui = root.ui_borrow();
                assert_eq!(
                    ui.emulator()
                        .with_input_parser(input, |_| ()),
                    Some(())
                );
                root.mux_borrow()
                    .with_registry_and_pane_process_and_screens_mut(|_, processes, screens| {
                        let io = processes
                            .get_mut(key)
                            .unwrap()
                            .io_mut();
                        io.install_endpoint(NativeEndpoint::create(pty.into(), true, true));
                        io.start_pipe(NativeEndpoint::create(pipe.into(), true, true));
                        let previous = screens
                            .get_mut(key)
                            .unwrap()
                            .install_input_parser(parser);
                        assert!(previous.is_none());
                    });
                let mode = install_mode_screen(root.ui_borrow(), key, Screen::default());
                let mode_lifetime = Modes::new(ui)
                    .with_mode(mode, |context| Rc::downgrade(&context.state::<TestMode>()))
                    .unwrap();
                assert_eq!(mode_lifetime.strong_count(), 1);
                let callback_log = Rc::clone(&log);
                let callback_parser = parser_lifetime.clone();
                let callback_cleanup = cleanup.clone();
                let callbacks = crate::app::test_support::prompt_release_witness(move || {
                    assert!(
                        callback_cleanup
                            .upgrade()
                            .is_none()
                    );
                    // These are simultaneous boundary observations, not individual drop callbacks.
                    assert_eq!(
                        pty_peer
                            .read(&mut [0])
                            .unwrap(),
                        0
                    );
                    assert_eq!(
                        pipe_peer
                            .read(&mut [0])
                            .unwrap(),
                        0
                    );
                    assert_eq!(mode_lifetime.strong_count(), 0);
                    assert_eq!(callback_parser.strong_count(), 1, "handle did not unregister at root drop");
                    callback_log
                        .borrow_mut()
                        .extend([
                            "PTY closed at prompt",
                            "pipe closed at prompt",
                            "mode state dropped at prompt",
                            "parser retained at prompt",
                            "root unavailable",
                            "prompt capture released",
                        ]);
                });
                let prompt = Prompt::new(
                    ui.prompt(),
                    PromptOptions {
                        continuation: Some(callbacks),
                        ..Default::default()
                    },
                );
                ui.with_pane_ui_mut(key, |ui| {
                    U::pane_ui::install_prompt(
                        ui,
                        prompt,
                        Rc::new(U::pane_prompt::new(None, PromptKind::PROMPT_TYPE_INVALID)),
                    )
                });
            }
            assert!(
                cleanup
                    .upgrade()
                    .is_some()
            );
            assert!(
                log.borrow()
                    .is_empty()
            );

            // When: no driver, semantic destroy or shutdown sequence runs.
            drop(root);

            // Then
            assert!(
                cleanup
                    .upgrade()
                    .is_none()
            );
            assert_eq!(parser_lifetime.strong_count(), 0);
            log.borrow_mut()
                .push("parser dropped by root return");
            assert_eq!(
                *log.borrow(),
                [
                    "PTY closed at prompt",
                    "pipe closed at prompt",
                    "mode state dropped at prompt",
                    "parser retained at prompt",
                    "root unavailable",
                    "prompt capture released",
                    "parser dropped by root return",
                ]
            );
        }
    }

    fn client(slot: u32) -> ClientKey {
        ClientKey::from_parts(slot, 1).expect("test client key is nonzero")
    }

    fn session(slot: u32) -> SessionKey {
        SessionKey::from_parts(slot, 1).expect("test session key is nonzero")
    }

    fn pane(slot: u32) -> PaneKey {
        PaneKey::from_parts(slot, 1).expect("test pane key is nonzero")
    }

    fn file(slot: u32, generation: u32) -> ClientFileKey {
        ClientFileKey::from_parts(slot, generation).expect("test file key is nonzero")
    }

    fn format_job(slot: u32) -> FormatJobKey {
        FormatJobKey::from_parts(slot, 1).expect("test format job key is nonzero")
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
        use super::*;
        use crate::platform::time::gmtime;
        use soma_test_harness::ChildTest;
        use std::time::Duration;

        /// Given isolated locale environments, when roots are constructed, then startup captures LC_TIME
        /// precedence while test roots remain POSIX even under a non-English host locale.
        #[test]
        fn startup_selection_is_fixed_and_test_roots_stay_posix() {
            let Ok(expected) = std::env::var("SOMA_TIME_ROOT_MONTH") else {
                for (all, time, lang, expected) in [
                    ("en_US.UTF-8", "zh_CN.UTF-8", "ru_RU.UTF-8", "January"),
                    ("", "zh_CN.UTF-8", "en_US.UTF-8", "一月"),
                    ("", "", "ru_RU.UTF-8", "января"),
                    ("C.UTF-8", "zh_CN.UTF-8", "ru_RU.UTF-8", "January"),
                    ("", "", "unknown-locale", "January"),
                    ("", "", "", "January"),
                ] {
                    let output = ChildTest::new(
                        "app::core::tests::time_locale::startup_selection_is_fixed_and_test_roots_stay_posix",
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
            let owner = CoreOwner::new(TimeLocale::from_environment());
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
        assert_eq!(size_of::<Option<RootId>>(), size_of::<u64>());
        assert!(!needs_drop::<RootId>());

        let owner = Box::new(CoreState::new());
        let handle = owner.handle();
        let before = owner
            .mux_borrow()
            .with_registry_mut(std::ptr::from_mut);
        let moved_owner = owner;
        let after = moved_owner
            .mux_borrow()
            .with_registry_mut(std::ptr::from_mut);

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
        let key = PaneKey::from_parts(1, 1).unwrap();
        assert_eq!(mux.with_pane_process(key, |_| panic!("unregistered process read")), None::<()>);
        mux.with_registry_and_pane_process_mut(|_, processes| {
            processes
                .register(key, PaneProcessRecord::default())
                .unwrap();
        });
        mux.with_pane_process_mut(key, |record| {
            record
                .process_mut()
                .set_pid(42)
        })
        .unwrap();
        assert_eq!(
            mux.with_registry_and_pane_process(|_, processes| processes
                .get(key)
                .unwrap()
                .process()
                .pid()),
            42
        );
        assert_eq!(
            mux.with_pane_process(key, |record| record
                .process()
                .pid()),
            Some(42)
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
        let key = PaneKey::from_parts(1, 1).unwrap();
        mux.with_registry_and_pane_process_mut(|_, processes| {
            processes
                .register(key, PaneProcessRecord::default())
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
        use super::*;
        use crate::emulator::input::{InputOwner, InputParserHandle};

        use crate::app::test_support::registered_parser_count;

        /// A lease has no destructor; store-wide shutdown alone frees a parser left registered at root teardown.
        #[test]
        fn lease_scope_exit_leaves_parser_for_store_wide_shutdown() {
            assert!(!needs_drop::<InputParserHandle>());
            let core = test_support::shared_core();
            let palette = Rc::new(RefCell::new(crate::kernel::colour::ColourPalette::default()));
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
                assert_eq!(registered_parser_count(&core), 1);
            }
            assert_eq!(registered_parser_count(&core), 1);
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
            assert_eq!(registered_parser_count(&core), 0);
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
            assert_eq!(registered_parser_count(&core), 0);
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
            assert_eq!(registered_parser_count(&core), 1);
        }

        /// Given a live parser, when explicitly released, then its registration and both deadlines disappear.
        #[test]
        fn parser_release_retires_its_driver_state() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let core = test_core();
            let mux = core.mux_borrow();
            let ui = core.ui_borrow();
            let parser = core
                .server_borrow()
                .with_input(None, |input| InputParserHandle::new(input, InputOwner::default()));
            ui.emulator()
                .with_input_parser(parser.owner(), |_| ())
                .expect("first parser is registered");
            let input = InputDeadlineOwner::new(1).unwrap();
            let deadline_owner = DeadlineOwner::Input(input);
            for kind in [DeadlineKind::InputGround, DeadlineKind::InputRequest] {
                mux.deadlines()
                    .arm(deadline_owner, kind, order(1), Instant::now());
            }
            assert_eq!(registered_parser_count(&core), 1);
            for kind in [DeadlineKind::InputGround, DeadlineKind::InputRequest] {
                assert!(
                    mux.deadlines()
                        .is_armed(deadline_owner, kind),
                    "parser deadline {kind:?} was not armed"
                );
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
            assert_eq!(registered_parser_count(&core), 0);
            for kind in [DeadlineKind::InputGround, DeadlineKind::InputRequest] {
                assert!(
                    !mux.deadlines()
                        .is_armed(deadline_owner, kind),
                    "parser deadline {kind:?} survived drop"
                );
            }
        }
    }

    #[test]
    fn borrowed_root_removes_owner_deadlines_immediately() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = Box::new(CoreState::new());
        let mux = owner.mux_borrow();
        let deadline_owner = DeadlineOwner::Client(client(1));
        let now = Instant::now();

        mux.deadlines()
            .arm(deadline_owner, DeadlineKind::ClientStatus, order(1), now);
        mux.deadlines()
            .arm(deadline_owner, DeadlineKind::ClientMessage, order(2), now);
        assert!(
            mux.deadlines()
                .is_armed(deadline_owner, DeadlineKind::ClientStatus)
        );
        assert!(
            mux.deadlines()
                .disarm(deadline_owner, DeadlineKind::ClientStatus)
        );
        assert!(
            !mux.deadlines()
                .is_armed(deadline_owner, DeadlineKind::ClientStatus)
        );
        assert_eq!(
            mux.deadlines()
                .remove_owner(deadline_owner),
            1
        );
        assert!(
            !mux.deadlines()
                .is_armed(deadline_owner, DeadlineKind::ClientMessage)
        );
    }

    #[test]
    fn role_deadline_order_survives_disarm_and_is_not_shared() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = Box::new(CoreState::new());
        let deadlines = owner
            .mux_borrow()
            .deadlines();
        let kinds = [DeadlineKind::ServerTidy, DeadlineKind::Redraw, DeadlineKind::AlertsDispatch];
        let orders = kinds.map(|kind| deadlines.role_deadline_order(kind));
        assert!(orders[0] < orders[1] && orders[1] < orders[2]);
        for (kind, order) in kinds
            .into_iter()
            .zip(orders)
        {
            deadlines.arm(DeadlineOwner::Role, kind, order, Instant::now());
            assert!(deadlines.disarm(DeadlineOwner::Role, kind));
            assert_eq!(deadlines.role_deadline_order(kind), order);
            deadlines.arm(DeadlineOwner::Role, kind, order, Instant::now());
            assert_eq!(deadlines.role_deadline_order(kind), order);
        }
        assert_eq!(deadlines.new_deadline_order(), order(4));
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
        enqueue_format_start(&core, format_job(1)).unwrap();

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
        use crate::client::test_support::client_file_owners;

        let first = CoreState::new();
        let second = CoreState::new();
        assert_eq!(
            client_file_owners::allocate_file_stream(
                first
                    .client_borrow()
                    .files()
            ),
            Ok(3)
        );
        assert_eq!(
            client_file_owners::allocate_file_stream(
                first
                    .client_borrow()
                    .files()
            ),
            Ok(4)
        );
        assert_eq!(
            client_file_owners::allocate_file_stream(
                second
                    .client_borrow()
                    .files()
            ),
            Ok(3)
        );
        assert_eq!(enqueue_format_start(&first, format_job(1)), Ok(start_request_id::new(1).unwrap()));
        assert_eq!(enqueue_format_start(&first, format_job(2)), Ok(start_request_id::new(2).unwrap()));
        assert_eq!(enqueue_format_start(&second, format_job(1)), Ok(start_request_id::new(1).unwrap()));

        let mut first_cutoff = first.format_start_turn_cutoff(64);
        assert_eq!(
            first.pop_format_start(&mut first_cutoff),
            Some(FormatStartRequest {
                id: start_request_id::new(1).unwrap(),
                job: format_job(1),
            })
        );
        assert_eq!(
            first.pop_format_start(&mut first_cutoff),
            Some(FormatStartRequest {
                id: start_request_id::new(2).unwrap(),
                job: format_job(2),
            })
        );
        let mut second_cutoff = second.format_start_turn_cutoff(64);
        assert_eq!(
            second.pop_format_start(&mut second_cutoff),
            Some(FormatStartRequest {
                id: start_request_id::new(1).unwrap(),
                job: format_job(1),
            })
        );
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

        let id = enqueue_format_start(&core, format_job(1)).unwrap();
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
        assert_eq!(enqueue_format_start(&core, format_job(2)), Err(PendingEnqueueError::ShuttingDown));
        let mut cutoff = core.format_start_turn_cutoff(64);
        assert_eq!(
            core.pop_format_start(&mut cutoff),
            Some(FormatStartRequest {
                id,
                job: format_job(1)
            })
        );
        assert_eq!(core.pop_format_start(&mut cutoff), None);

        flag.0
            .store(false, Ordering::SeqCst);
        assert_eq!(core.poll_pending_work(&mut context), Poll::Pending);
        assert_eq!(enqueue_format_start(&core, format_job(3)), Err(PendingEnqueueError::ShuttingDown));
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
        use crate::kernel::test_support::pack;
        use crate::text::utf8::Utf8Char;

        let core = test_core();
        let characters = core
            .format_borrow()
            .characters();
        let grin = Utf8Char::from_parts("😀".as_bytes(), 2);
        let packed = pack(characters, &grin).expect("room in the registry");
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
        use crate::kernel::test_support::pack;
        use crate::text::utf8::Utf8Char;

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
        let packed = pack(&characters, &grin).unwrap();
        widths.replace_overrides(BTreeMap::from([(0x1f600, 1)]));
        drop(core);
        assert_eq!(
            characters
                .unpack(packed)
                .as_bytes(),
            grin.as_bytes()
        );
        assert_eq!(pack(&characters, &grin), Some(packed));
        assert_eq!(widths.lookup(0x1f600), (1, true));
    }

    mod window_ui {
        use super::{CoreState, U, test_core};
        use crate::app::test_support::clients::register_test_client;
        use crate::kernel::border::BoxLines;
        use crate::kernel::geometry::{Point, Size};
        use crate::kernel::key::Key;
        use crate::kernel::model_key::WindowKey;
        use crate::kernel::target::ResolvedTarget;
        use crate::mux::test_support::{model_registry, window, window_registry_mut};
        use crate::mux::window::WindowRegistryMut;
        use crate::server::window_menu::display_menu as menu_display;
        use crate::ui::overlay::menu::{Menu, MenuDisplayOptions, MenuFlags};
        #[cfg(debug_assertions)]
        use std::panic::{AssertUnwindSafe, catch_unwind};
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        /// Companion records follow externally issued generations and can be registered again after retirement.
        #[test]
        fn registration_access_and_retirement_round_trip() {
            let core = CoreState::new();
            let ui = core.ui_borrow();
            let key = WindowKey::from_parts(1, 1).unwrap();
            let other_generation = WindowKey::from_parts(1, 2).unwrap();
            assert_eq!(ui.with_window_ui(key, |_| ()), None);
            assert_eq!(ui.with_window_ui_mut(key, |_| ()), None);

            ui.windows()
                .register(key);
            assert_eq!(ui.with_window_ui(key, |_| ()), Some(()));
            assert_eq!(
                ui.with_window_ui_mut(key, |ui| U::window_ui::set_menu_last(
                    ui,
                    Point {
                        x: 3,
                        y: 4
                    }
                )),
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
            let key = WindowKey::from_parts(1, 1).unwrap();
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
            let key = WindowKey::from_parts(1, 1).unwrap();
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
            let key = WindowKey::from_parts(1, 1).unwrap();
            ui.windows()
                .register(key);

            let panic = catch_unwind(AssertUnwindSafe(|| {
                ui.with_window_ui_mut(key, |_| ui.with_window_ui(key, |_| ()))
            }));

            assert!(panic.is_err());
        }

        /// Both menu removal and record retirement release the UI borrow before one-shot cancellation.
        #[test]
        fn menu_teardown_allows_cancel_to_reenter_ui_and_models() {
            for retire_record in [false, true] {
                let core = test_core();
                let mux = core.mux_borrow();
                // The menu screen reads window options during initialisation.
                crate::config::test_support::install_non_command_defaults(
                    core.mux_borrow()
                        .globals(),
                );
                let size = Size {
                    width: 80,
                    height: 24,
                };
                let owner = window(mux, size);
                let key = mux.with_registry_mut(|registry| {
                    window_registry_mut::create_window(&mut WindowRegistryMut::new(registry), owner)
                });
                let cancelled;
                {
                    let ui = core.ui_borrow();
                    ui.windows()
                        .register(key);
                    assert!(
                        !ui.with_window_ui(key, |ui| ui
                            .menu()
                            .is_some())
                            .unwrap_or(false)
                    );
                    assert!(!crate::ui::overlay::menu::resize_window_menu(ui, key, size));
                    let client = register_test_client(&core, b"window-ui-cancel");
                    let target = ResolvedTarget {
                        window: Some(key),
                        ..ResolvedTarget::ZEROED
                    };
                    cancelled = Arc::new(AtomicBool::new(false));
                    let observed = Arc::clone(&cancelled);
                    let root = Arc::downgrade(&core.shared_state());
                    assert_eq!(
                        menu_display(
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
                                callback: Some(crate::server::test_support::menu_probe::completion(
                                    move |supplied_server, index, choice| {
                                        assert!(supplied_server.is_none());
                                        assert_eq!((index, choice), (u32::MAX, Key::NONE));
                                        let core = root
                                            .upgrade()
                                            .unwrap();
                                        let has_menu = core
                                            .ui_borrow()
                                            .with_window_ui(key, |ui| {
                                                ui.menu()
                                                    .is_some()
                                            });
                                        assert_eq!(has_menu, if retire_record { None } else { Some(false) });
                                        core.mux_borrow()
                                            .with_registry(|registry| {
                                                assert_eq!(
                                                    registry
                                                        .window_storage(key)
                                                        .is_some(),
                                                    !retire_record
                                                );
                                            });
                                        assert!(
                                            !observed.swap(true, Ordering::SeqCst),
                                            "menu cancellation repeated"
                                        );
                                    }
                                )),
                            },
                        ),
                        Some(())
                    );
                    assert!(!cancelled.load(Ordering::SeqCst));
                    assert!(
                        ui.with_window_ui(key, |ui| ui
                            .menu()
                            .is_some())
                            .unwrap_or(false)
                    );
                    assert!(crate::ui::overlay::menu::resize_window_menu(
                        ui,
                        key,
                        Size {
                            width: 8,
                            height: 2
                        }
                    ));
                    let origin = ui.with_window_ui(key, |ui| {
                        let area = U::menu_state::area(
                            ui.menu()
                                .unwrap(),
                        );
                        area.origin
                    });
                    assert_eq!(origin, Some(Point::default()));

                    if retire_record {
                        let owner = mux.with_registry_mut(|registry| {
                            model_registry::detach_window_index(registry, key);
                            registry
                                .window_mut(key)
                                .unwrap()
                                .mark_destroyed();
                            model_registry::take_destroyed_window_if_orphaned(registry, key)
                                .unwrap()
                                .unwrap()
                        });
                        drop(
                            ui.windows()
                                .take(key),
                        );
                        drop(owner);
                    } else {
                        crate::ui::overlay::menu::take_menu(ui, key);
                    }

                    assert!(cancelled.load(Ordering::SeqCst));
                    assert!(
                        !ui.with_window_ui(key, |ui| ui
                            .menu()
                            .is_some())
                            .unwrap_or(false)
                    );
                    assert!(!crate::ui::overlay::menu::resize_window_menu(ui, key, size));
                    crate::ui::overlay::menu::take_menu(ui, key);
                    drop(
                        ui.windows()
                            .take(key),
                    );
                }
                drop(core);
                assert!(cancelled.load(Ordering::SeqCst));
            }
        }
    }
}
