use std::future::{Future, poll_fn};
use std::io;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use soma_client::client_timer::{ClientDue, ClientTimer};
use soma_client::file::client_files::ClientFiles;
use soma_command::format_jobs::FormatJobs;
use soma_command::pending::file_operation;
use soma_emulator::emulator_timer::{EmulatorDue, EmulatorTimer, EmulatorTimerOwner};
use soma_emulator::input::parser::input_parser::input_handle_deadline;
use soma_emulator::screen_write::synchronized_output::screen_write_handle_synchronized_output_due;
use soma_format::format_start_request::FormatStartRequest;
use soma_format::jobs::format_job::format_shutdown_jobs;
use soma_id::model_key::{ClientFileKey, ClientKey};
use soma_interaction::key_dispatch::server_client_click_deadline;
use soma_interaction::mode::copy::mode::window_copy_handle_deadline;
use soma_interaction::mode::panes::window_panes_handle_deadline;
use soma_job::job_registry::{JobRequest, apply_job_request, job_kill_all};
use soma_log::log_bytes::LogBytes;
use soma_mux::alerts::Alerts;
use soma_mux::deferred_free::DeferredFree;
use soma_mux::mux_effects as soma_mux_mux_effects;
use soma_mux::mux_timer::{MuxDue, MuxTimer, MuxTimerOwner};
use soma_mux::window::panes::Panes;
use soma_proc::process;
use soma_proc::process::Process;
#[cfg(soma_internal_resource_probe)]
use soma_resource_probe::census::native_resource_snapshot::NativeResourceSnapshot;
#[cfg(soma_internal_resource_probe)]
use soma_resource_probe::census::resource_census::ResourceCensus;
use soma_resource_probe::recorder::imp;
use soma_runtime::runtime_startup;
use soma_runtime::signal::SignalReceivers;
use soma_server::client_loop::server_client_handle_redraw_due;
use soma_server::server_io::ServerIo;
use soma_server::server_timer::{ServerDue, ServerTimer, ServerTimerOwner};
use soma_server::terminal_viewport::screen_write_handle_offset_due;
use soma_server::{
    alerts, client_lifecycle, client_loop, client_terminal, monitor_reports, mux_effects, session_lifecycle,
    session_lock, window_lifecycle,
};
use soma_tmux_transport::peer_message::PeerMessage;
use soma_tmux_transport::peer_session::PeerEvent;
use soma_tmux_transport::peers::{PeerId, Peers};
use soma_tty::tty_timer::{TtyDue, TtyTimer};
use soma_turn::scheduler::{Phase, Scheduler, Spawner};
use soma_ui::mode::clock::clock_mode::window_clock_handle_deadline;
use soma_ui::status;
use soma_ui::status::status_line::status_handle_deadline;
use soma_ui::ui_timer::{UiDue, UiTimer, UiTimerOwner};
use tokio::runtime::Runtime;
use tokio::task::LocalSet;
use tokio::time::{Instant, Sleep, timeout_at};
use tokio::{task as tokio_task, time};

use crate::connection;
use crate::core::CoreState;
use crate::core_owner::CoreOwner;
use crate::file_session::FileSession;
use crate::phases::{FILE, JOB, PEER, PHASE_COUNT};
#[cfg(soma_internal_resource_probe)]
use crate::resource_census;
use crate::role::client::client_role::client_dispatch;
use crate::role::server::server_handle_tidy_due;
use crate::role_timers::RoleDue;
use crate::tty_session::TtySession;

pub(crate) const SIGNAL_DISPATCH_QUANTUM: usize = 64;
pub(crate) const DATA_DISPATCH_QUANTUM: usize = 64;
pub(crate) const DEADLINE_DISPATCH_QUANTUM: usize = 64;
pub(crate) const PEER_DISPATCH_QUANTUM: usize = 64;
pub(crate) const PENDING_WORK_DISPATCH_QUANTUM: usize = 64;
pub(crate) const SHUTDOWN_OWNER_DEADLINE: Duration = Duration::from_secs(5);

/// The fixed process-wide steps shared by client and server roles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProcessStage {
    PublishOutbox,
    Wait,
    BeginTurn,
    Signals,
    Peers,
    RetirePeers,
}

const PROCESS_TURN: [ProcessStage; 7] = [
    ProcessStage::PublishOutbox,
    ProcessStage::Wait,
    ProcessStage::BeginTurn,
    ProcessStage::Signals,
    ProcessStage::Peers,
    ProcessStage::RetirePeers,
    ProcessStage::PublishOutbox,
];

/// Synchronous role callback for driver-delivered signal counts, never an OS signal-handler entry point.
type SignalCallback = fn(&CoreState, i32, &mut IoState);

/// Drives a complete process role on one current-thread runtime and local task set.
/// Call after bootstrap daemon forks and outside another runtime; runtime construction errors
/// are returned before the role future is created. The role's own result remains the output.
pub(crate) fn run_role<R>(role_main: impl FnOnce() -> R) -> io::Result<R::Output>
where
    R: Future,
{
    let runtime = build_role_runtime(runtime_startup::build_current_thread)?;
    let local = LocalSet::new();
    Ok(runtime.block_on(local.run_until(role_main())))
}

fn build_role_runtime(builder: impl FnOnce() -> io::Result<Runtime>) -> io::Result<Runtime> {
    builder()
}

/// The role driver's I/O owners: the peer table and the process role.
/// Every stream lives in the role's resource table and runs in the phase scheduler; field drop order releases peers
/// (their stream handles and task scopes) before the final root owner. Dropping this value is not a
/// substitute for the driver's explicit async shutdown.
pub(crate) struct IoState {
    peers: Peers,
    process: Process,
    signal_callback: Option<SignalCallback>,
    // Dropped last so every stream handle and task scope is gone before the role root is destroyed.
    core: CoreOwner,
}

impl IoState {
    /// Takes ownership of the root, installs its scheduler and jobs, and creates the peer table.
    pub(super) fn new(core: CoreOwner, spawner: Spawner) -> Self {
        core.install_scheduler(spawner.clone());
        // Peer sockets and job streams share the role's resource table, so the census counts their buffers with every
        // other stream.
        let io = Rc::clone(
            core.mux_borrow()
                .streams()
                .io(),
        );
        let peers = Peers::new(io, spawner, PEER);
        Self {
            peers,
            process: Process::default(),
            signal_callback: None,
            core,
        }
    }

    /// Lends the jobs and the turn request to one synchronous server operation, without the role root.
    pub(crate) fn context(&mut self) -> ServerIo<'_> {
        self.core
            .server_io()
    }

    /// Exclusively borrows the process role without transferring ownership.
    pub(crate) fn process(&mut self) -> &mut Process {
        &mut self.process
    }

    /// Ordinary-build twin; no resource census is evaluated without the probe cfg.
    #[cfg(not(soma_internal_resource_probe))]
    pub(crate) fn resource_snapshot(&self) {}

    /// Borrows the role's real resource owners without retaining any resource.
    #[cfg(soma_internal_resource_probe)]
    pub(crate) fn resource_snapshot(&self) -> NativeResourceSnapshot {
        // An uninitialized process role has no peer table to report yet.
        let census_peers = |census: &mut ResourceCensus| {
            if self
                .process
                .is_initialized()
            {
                self.peers
                    .census(census);
            }
        };
        self.core
            .server_io()
            .with_jobs(|jobs| resource_census::collect(&self.core, jobs, census_peers))
    }
}

/// Owns one process role's signal receivers, synchronous root, task scheduler and I/O state.
///
/// Waiting collects progress without retaining domain borrows; the role then chooses the order of synchronous,
/// quota-limited dispatch turns and maintenance. Every stream's read/write loop and sessions run in their home phase
/// through the scheduler, and sessions report to their owners' queues. Signals are dropped before the I/O state,
/// whose root owner outlives its resources; orderly async shutdown is an explicit role operation.
pub(crate) struct RoleDriver {
    // Signals and every I/O owner drop before `io` releases the role root.
    signals: SignalReceivers,
    // The role's one timer wait: the timer tables are plain data, and this sleep is retargeted to their earliest
    // due time before each wait (plans/crate-decoupling.md §5).
    timer: Pin<Box<Sleep>>,
    // Task futures are released before the I/O state's final role-root owner.
    scheduler: Scheduler,
    io: IoState,
}

impl RoleDriver {
    /// Installs role signal receivers after bootstrap daemon forks, with role signals still blocked.
    /// Must run inside the role runtime; pane and job exec forks may still occur later.
    /// Returns signal-installation errors before constructing the I/O state around the owned root.
    pub(crate) fn start(core: CoreOwner) -> io::Result<Self> {
        let now = Instant::now();
        // Startup arms timers (the hourly tidy) before the first turn, relative to when the role started.
        core.turn_time()
            .sample(now.into_std());
        let signals = SignalReceivers::install(&process::ROLE_SIGNALS)?;
        let scheduler = Scheduler::new(PHASE_COUNT);
        let io = IoState::new(core, scheduler.spawner());
        Ok(Self {
            signals,
            timer: Box::pin(time::sleep_until(now)),
            scheduler,
            io,
        })
    }

    /// Installs the role process and its app-owned signal callback before any process turn runs.
    pub(crate) fn install_process(&mut self, process: Process, signal_callback: SignalCallback) {
        self.io
            .process = process;
        self.io
            .signal_callback = Some(signal_callback);
    }

    /// Waits for a signal, a due timer, queued owner work, a pending session report or a runnable task.
    /// An explicitly requested turn or queued owner work bypasses waiting. Signal receiver failures propagate; no
    /// domain callback runs here.
    pub(crate) async fn wait_for_progress(&mut self) -> io::Result<()> {
        let Self {
            io,
            signals,
            timer,
            scheduler,
        } = self;
        if io
            .core
            .take_core_turn_request()
            || io
                .core
                .deferred_free_turn_cutoff(1)
                != 0
            || io
                .core
                .has_file_done()
            || io
                .core
                .has_format_start()
            || io
                .core
                .has_job_request()
        {
            return Ok(());
        }
        poll_fn(|context| {
            let signal = signals.poll_progress(context);
            // Nothing armed means no timer wait, even if the retained sleep already expired.
            let deadline = match io
                .core
                .next_timer_due()
            {
                Some(due) => {
                    let due = Instant::from_std(due);
                    if timer.deadline() != due {
                        timer
                            .as_mut()
                            .reset(due);
                    }
                    timer
                        .as_mut()
                        .poll(context)
                }
                None => Poll::Pending,
            };
            let pending_work = io
                .core
                .poll_pending_work(context);
            let command = io
                .core
                .command_borrow();
            let releases = command
                .command_state()
                .poll_releases(context);
            let commands = command
                .command_state()
                .tasks()
                .poll_woken(context);
            // Session reports are pushed while their phase runs; a report beyond the quantum waits for a turn.
            let reported = io
                .peers
                .ready_len()
                != 0
                || io
                    .core
                    .server_io()
                    .with_jobs(|jobs| jobs.has_reports());
            let runnable = scheduler.poll_runnable(context);
            let any_ready = deadline.is_ready()
                || pending_work.is_ready()
                || releases.is_ready()
                || commands.is_ready()
                || signal.is_ready()
                || reported
                || runnable.is_ready();

            if let Poll::Ready(Err(error)) = signal {
                return Poll::Ready(Err(error));
            }
            if any_ready { Poll::Ready(Ok(())) } else { Poll::Pending }
        })
        .await
    }

    /// Delivers counted role signals in receiver order up to the signal quantum.
    /// Each callback borrows the role's I/O owner; remaining counts stay pending.
    pub(crate) fn dispatch_signal_turn(
        &mut self,
        mut dispatch: impl FnMut(&mut IoState, i32),
    ) -> io::Result<usize> {
        let Self {
            io,
            signals,
            ..
        } = self;
        Ok(signals.dispatch_bounded(SIGNAL_DISPATCH_QUANTUM, |signum| dispatch(io, signum)))
    }

    /// Runs the peer phase -- socket writes and reads -- then services the session reports it left, at most
    /// `PEER_DISPATCH_QUANTUM` of them. The cutoff is taken first, so a peer whose service lets its session report
    /// again waits for the next turn. A service runs its owner's dispatch callbacks, which take the whole driver.
    pub(crate) fn dispatch_peer_turn(&mut self) -> usize {
        self.drain_phase(PEER);
        let cutoff = self
            .io
            .peers
            .ready_len()
            .min(PEER_DISPATCH_QUANTUM);
        let mut dispatched = 0;
        while dispatched < cutoff {
            let Some((id, event)) = self
                .io
                .peers
                .pop_ready()
            else {
                break;
            };
            service_peer(id, event, self);
            dispatched += 1;
        }
        dispatched
    }

    /// The role's job pass (upstream: the job bufferevent callbacks): job I/O loops, sessions and completion tasks
    /// run, then reports are dispatched up to the data quantum. A report that releases a job also releases its owner;
    /// each leaf checks for owners removed by reentrant callbacks.
    pub(crate) fn dispatch_jobs(&mut self) {
        let root = self
            .io
            .core
            .shared_state();
        let command = root.command_borrow();
        self.drain_phase(JOB);
        let io = root.server_io();
        for _ in 0..DATA_DISPATCH_QUANTUM {
            let Some(report) = io.with_jobs(|jobs| jobs.take_report()) else {
                break;
            };
            FormatJobs::new(command).report(&io, report);
        }
    }

    /// Runs this turn's runnable tasks of `phase`, at most `DATA_DISPATCH_QUANTUM` of them.
    pub(crate) fn drain_phase(&mut self, phase: Phase) -> usize {
        self.scheduler
            .drain(phase, DATA_DISPATCH_QUANTUM)
    }

    /// The role root, for passes that start tasks.
    pub(crate) fn root(&self) -> Arc<CoreState> {
        self.io
            .core
            .shared_state()
    }

    /// Answers the probe requests control input handed over this turn, before queued commands run.
    pub(crate) fn answer_control_probes(&self) {
        let core: &CoreState = &self
            .io
            .core;
        core.control_probes()
            .answer(core, || {
                self.io
                    .resource_snapshot()
            });
    }

    /// Delivers the budgeted completion prefix, starts the local streams opened since the last pass and runs the
    /// file phase (their I/O loops and sessions), then retries peer pushes.
    pub(crate) fn dispatch_file_work(&mut self, remaining: &mut usize) {
        let root = self
            .io
            .core
            .shared_state();
        let core = root.as_ref();
        while let Some(key) = self.pop_file_done(remaining) {
            file_deliver_completion(core, key);
        }
        FileSession::start_all(&root);
        self.drain_phase(FILE);
        ClientFiles::new(core.client_borrow()).retry_pending_pushes();
    }

    /// Dispatches deadlines due at one sampled instant, up to the deadline quantum.
    /// Freezes the revision cutoff before callbacks so deadlines armed during dispatch wait for another turn.
    pub(crate) fn dispatch_deadline_turn(
        &mut self,
        mut dispatch: impl FnMut(&mut ServerIo<'_>, RoleDue),
    ) -> usize {
        // Callbacks rearm relative to the instant their timers were found due, as tmux's do with libevent's
        // cached time.
        let now = Instant::now().into_std();
        self.io
            .core
            .turn_time()
            .sample(now);
        let revision_cutoff = self
            .io
            .core
            .deadline_revision_cutoff();
        let mut dispatched = 0;
        while dispatched < DEADLINE_DISPATCH_QUANTUM {
            let Some(due) = self
                .io
                .core
                .pop_due(now, revision_cutoff)
            else {
                break;
            };
            dispatch(
                &mut self
                    .io
                    .context(),
                due,
            );
            dispatched += 1;
        }
        dispatched
    }

    /// Routes the bounded deadline turn before client maintenance, releasing owner borrows before effects.
    /// Returns how many deadlines were dispatched.
    pub(crate) fn dispatch_client_deadlines(&mut self) -> usize {
        // Step 1: retain the driver's frozen revision cutoff and dispatch quantum.
        let root = self
            .io
            .core
            .shared_state();
        self.dispatch_deadline_turn(|_io, due| match due {
            RoleDue::Server(due) => Self::dispatch_server_deadline(&root, due),
            RoleDue::Emulator(due) => Self::dispatch_emulator_deadline(&root, due),
            RoleDue::Mux(due) => Self::dispatch_mux_deadline(&root, due),
            RoleDue::Client(due) => Self::dispatch_client_deadline(&root, due),
            RoleDue::Monitor(due) => monitor_reports::handle_deadline(root.server_borrow(), due),
            RoleDue::Ui(due) => Self::dispatch_ui_deadline(&root, due),
            RoleDue::Tty(due) => Self::dispatch_tty_deadline(&root, due),
            RoleDue::Command(due) => root
                .command_borrow()
                .command_timers()
                .fire(due.owner),
        })
    }

    /// Routes a model timer to its live session, window or pane, or to the alert queue; retired owners stay inert.
    fn dispatch_mux_deadline(core: &CoreState, due: MuxDue) {
        let mux = core.mux_borrow();
        let server = core.server_borrow();
        match due.owner {
            MuxTimerOwner::Session(_) => session_lock::handle_deadline(server, due),
            MuxTimerOwner::Window(key) => {
                // The name timer is applied inside the lookup borrow; silence queues alerts outside it.
                let exists = mux.with_registry(|registry| {
                    let Some(window) = registry.window(key) else {
                        return false;
                    };
                    if due.kind == MuxTimer::WindowName {
                        window.handle_name_deadline(due);
                    }
                    true
                });
                if exists && due.kind == MuxTimer::WindowSilenceAlert {
                    Alerts::new(mux).handle_silence_due(key, due);
                }
            }
            MuxTimerOwner::Pane(key) => {
                let exists = mux.with_registry(|registry| {
                    registry
                        .pane(key)
                        .is_some()
                });
                if exists {
                    let mut fx = soma_mux_mux_effects::MuxEffects::new();
                    Panes::new(mux).handle_scrollbar_due(key, due, &mut fx);
                    mux_effects::flush(server, &mut fx);
                }
            }
            MuxTimerOwner::AlertQueue => alerts::handle_dispatch_due(server, due),
        }
    }

    /// Routes an emulator timer to the parser or pane screen owning it; owners retired since arming stay inert.
    fn dispatch_emulator_deadline(core: &CoreState, due: EmulatorDue) {
        match (due.owner, due.kind) {
            (EmulatorTimerOwner::Parser(owner), EmulatorTimer::Parser(timer)) => {
                core.server_borrow()
                    .with_input(None, |input| input_handle_deadline(input, owner, timer, due));
            }
            (EmulatorTimerOwner::Pane(key), EmulatorTimer::SynchronizedOutput) => {
                core.ui_borrow()
                    .with_pane_writer(key, |writer| screen_write_handle_synchronized_output_due(writer, key));
            }
            // `EmulatorTimer::belongs_to` rejects every other pairing when the timer is armed.
            _ => {}
        }
    }

    /// Routes a server timer; each leaf releases lookup borrows before effects.
    fn dispatch_server_deadline(core: &CoreState, due: ServerDue) {
        match (due.owner, due.kind) {
            // The resize timer only ends the delay; the next client loop applies the queued resize.
            (ServerTimerOwner::Pane(key), ServerTimer::PaneResize) => core
                .mux_borrow()
                .with_registry(|registry| {
                    if let Some(pane) = registry.pane(key) {
                        soma_log::log_debug!(
                            "server_client_handle_resize_due: %{} resize timer expired",
                            pane.id()
                                .get()
                        );
                    }
                }),
            (ServerTimerOwner::Server, ServerTimer::Tidy) => server_handle_tidy_due(core),
            (ServerTimerOwner::Server, ServerTimer::Redraw) => server_client_handle_redraw_due(),
            // `ServerTimer::belongs_to` rejects every other pairing when the timer is armed.
            _ => {}
        }
    }

    /// Routes a presentation timer to its live window or to a mode still on its pane's stack.
    fn dispatch_ui_deadline(core: &CoreState, due: UiDue) {
        let ui = core.ui_borrow();
        let command = core.command_borrow();
        match due.owner {
            UiTimerOwner::Window(key) => {
                let exists = core
                    .mux_borrow()
                    .with_registry(|registry| {
                        registry
                            .window(key)
                            .is_some()
                    });
                if exists {
                    screen_write_handle_offset_due(core.server_borrow(), key, due);
                }
            }
            UiTimerOwner::Mode(mode) => {
                // A mode popped since arming is inert even while its storage is still retained.
                let on_stack = ui
                    .with_pane_ui(mode.pane(), |ui| {
                        ui.mode_ids()
                            .contains(&mode)
                    })
                    .unwrap_or(false);
                if !on_stack {
                    return;
                }
                match due.kind {
                    UiTimer::WindowClock => window_clock_handle_deadline(ui, mode, due),
                    UiTimer::DisplayPanes => window_panes_handle_deadline(command, mode, due),
                    UiTimer::CopyDrag | UiTimer::CopyRefresh => window_copy_handle_deadline(command, mode, due),
                    UiTimer::WindowOffset => {}
                }
            }
        }
    }

    /// Resolves the live TTY by its resource epoch before invoking its timer callback.
    ///
    /// # Panics
    /// Every registered TTY client must carry its registry key.
    fn dispatch_tty_deadline(core: &CoreState, due: TtyDue) {
        let server = core.server_borrow();
        let client = core
            .client_borrow()
            .with_clients(|clients| {
                clients
                    .clients()
                    .find_map(|client| {
                        let native = client
                            .tty()
                            .native();
                        (native.deadline_owner() == Some(due.owner)).then_some(
                            client
                                .key()
                                .expect("TTY client key"),
                        )
                    })
            });
        if let Some(client) = client {
            if due.kind == TtyTimer::Key {
                server.with_terminal_input(client, |input| input.set_key_expired(true));
                while TtySession::next_key(core, client) {}
                server.with_terminal_input(client, |input| input.set_key_expired(false));
            } else {
                client_terminal::handle_deadline(server, client, due);
            }
        }
    }

    /// Delivers repeat/click/exit, status or format expiry only while the client still exists.
    fn dispatch_client_deadline(core: &CoreState, due: ClientDue) {
        let key = due.owner;
        let exists = core
            .client_borrow()
            .with_clients(|clients| {
                clients
                    .client(key)
                    .is_some()
            });
        if !exists {
            return;
        }
        match due.kind {
            ClientTimer::KeyRepeat | ClientTimer::Exit => {
                client_loop::server_client_handle_deadline(core.server_borrow(), key, due)
            }
            ClientTimer::Click => server_client_click_deadline(
                core.command_borrow(),
                core.client_borrow()
                    .clients(),
                key,
            ),
            ClientTimer::Status | ClientTimer::Message => status_handle_deadline(core.ui_borrow(), key, due),
            ClientTimer::FormatCycle => status::status_line::format_handle_cycle_due(core.ui_borrow(), key, due),
        }
    }

    /// Delivers FIFO reclamation keys within a frozen, bounded count at a safe turn boundary.
    /// Reentrant frees wait for a later turn; the caller must invoke this outside owner callbacks.
    pub(crate) fn dispatch_deferred_free_turn(
        &mut self,
        mut dispatch: impl FnMut(&mut ServerIo<'_>, DeferredFree),
    ) -> usize {
        let mut remaining = self
            .io
            .core
            .deferred_free_turn_cutoff(DEADLINE_DISPATCH_QUANTUM);
        let mut dispatched = 0;
        while let Some(deferred) = self
            .io
            .core
            .pop_deferred_free(&mut remaining)
        {
            dispatch(&mut self.io_context(), deferred);
            dispatched += 1;
        }
        dispatched
    }

    /// Reclaims model owners only at the role's bounded turn boundary.
    pub(crate) fn dispatch_deferred_frees(&mut self) {
        let root = self
            .io
            .core
            .shared_state();
        let core = root.as_ref();
        let command = core.command_borrow();
        command
            .command_state()
            .apply_releases(command);
        let server = core.server_borrow();
        self.dispatch_deferred_free_turn(|_io, deferred| match deferred {
            DeferredFree::Client(key) => {
                if core
                    .client_borrow()
                    .with_clients(|clients| {
                        clients
                            .client(key)
                            .is_some()
                    })
                {
                    client_lifecycle::free_deferred(server, key);
                }
            }
            DeferredFree::Pane(key) => {
                if core
                    .mux_borrow()
                    .with_registry(|registry| {
                        registry
                            .pane(key)
                            .is_some()
                    })
                {
                    window_lifecycle::reclaim_pane(server, key);
                }
            }
            DeferredFree::Session(key) => session_lifecycle::reclaim_session(server, key),
            DeferredFree::WinLink(key) => {
                core.mux_borrow()
                    .with_registry_mut(|registry| registry.remove_winlink(key));
            }
        });
    }

    /// Whether root-owned reclamation requests still need a safe-point dispatch.
    pub(crate) fn has_deferred_frees(&self) -> bool {
        self.io
            .core
            .deferred_free_turn_cutoff(1)
            != 0
    }

    /// Snapshots this turn's file-completion cutoff. Reentrant enqueues wait
    /// for the next turn, and stale keys still consume one returned slot.
    pub(crate) fn file_done_turn_cutoff(&self) -> usize {
        self.io
            .core
            .file_done_turn_cutoff(PENDING_WORK_DISPATCH_QUANTUM)
    }

    /// Transfers the next completion within a frozen count, or `None` when the count or queue is exhausted.
    pub(crate) fn pop_file_done(&mut self, remaining: &mut usize) -> Option<ClientFileKey> {
        self.io
            .core
            .pop_file_done(remaining)
    }

    /// Whether any file completion remains, including entries outside the current turn's cutoff.
    pub(crate) fn has_pending_file_done(&self) -> bool {
        self.io
            .core
            .has_file_done()
    }

    /// Snapshots this turn's format-start cutoff. Reentrant enqueues wait for
    /// the next turn, and stale keys still consume one returned slot.
    pub(crate) fn format_start_turn_cutoff(&self) -> usize {
        self.io
            .core
            .format_start_turn_cutoff(PENDING_WORK_DISPATCH_QUANTUM)
    }

    /// Transfers the next format start within a frozen count; empty or exhausted turns yield `None`.
    pub(crate) fn pop_format_start(&mut self, remaining: &mut usize) -> Option<FormatStartRequest> {
        self.io
            .core
            .pop_format_start(remaining)
    }

    /// Starts queued format jobs within the frozen request budget, consuming stale tickets too.
    pub(crate) fn dispatch_format_starts(&mut self, remaining: &mut usize) {
        let root = self
            .io
            .core
            .shared_state();
        let core = root.as_ref();
        while let Some(request) = self.pop_format_start(remaining) {
            let mut io = self.io_context();
            FormatJobs::new(core.command_borrow()).start(request, &mut io);
        }
    }

    /// Whether format starts still require admission, even if the current turn's count is exhausted.
    pub(crate) fn has_pending_format_start(&self) -> bool {
        self.io
            .core
            .has_format_start()
    }

    /// Freezes a bounded count of job operations; operations queued by callbacks wait for another turn.
    pub(crate) fn job_request_turn_cutoff(&self) -> usize {
        self.io
            .core
            .job_request_turn_cutoff(PENDING_WORK_DISPATCH_QUANTUM)
    }

    /// Transfers one owned job operation within the frozen count, or `None` when no eligible work remains.
    pub(crate) fn pop_job_request(&mut self, remaining: &mut usize) -> Option<JobRequest> {
        self.io
            .core
            .pop_job_request(remaining)
    }

    /// Applies queued job requests within the frozen budget; stale targets are ignored by the leaf.
    pub(crate) fn dispatch_job_requests(&mut self, remaining: &mut usize) {
        while let Some(request) = self.pop_job_request(remaining) {
            self.io
                .context()
                .with_jobs(|jobs| apply_job_request(jobs, request));
        }
    }

    /// Whether root-owned job operations still need driver dispatch.
    pub(crate) fn has_pending_job_request(&self) -> bool {
        self.io
            .core
            .has_job_request()
    }

    /// Exclusively borrows this role's I/O facilities for one synchronous operation.
    pub(crate) fn io_context(&mut self) -> ServerIo<'_> {
        self.io
            .context()
    }

    /// Borrows the role's transport owner without transferring root ownership.
    pub(super) fn io_state(&mut self) -> &mut IoState {
        &mut self.io
    }

    /// Borrows the process role for a synchronous operation.
    pub(crate) fn process_mut(&mut self) -> &mut Process {
        &mut self
            .io
            .process
    }

    /// Exclusively borrows the peer table without transferring transport ownership.
    pub(crate) fn peers_mut(&mut self) -> &mut Peers {
        &mut self
            .io
            .peers
    }

    /// Begins shutdown of format, file and job owners, then dispatches their remaining work to closure.
    /// Rejects new format starts before cancellation and waits outside domain borrows. Event cleanups
    /// release only after these owners and their pending queues are empty. Propagates driver errors
    /// or returns `TimedOut` if the owner shutdown deadline expires; it does not join every role task.
    pub(crate) async fn close_pending_owners(&mut self) -> io::Result<()> {
        let root = self
            .io
            .core
            .shared_state();
        let core = root.as_ref();
        core.begin_shutdown();
        format_shutdown_jobs(core.format_borrow());
        ClientFiles::new(core.client_borrow()).shutdown();
        core.server_io()
            .with_jobs(job_kill_all);

        let deadline = Instant::now() + SHUTDOWN_OWNER_DEADLINE;
        loop {
            let mut format_remaining = self.format_start_turn_cutoff();
            let mut file_remaining = self.file_done_turn_cutoff();
            let mut job_remaining = self.job_request_turn_cutoff();
            self.dispatch_job_requests(&mut job_remaining);
            self.dispatch_jobs();
            self.dispatch_format_starts(&mut format_remaining);
            self.dispatch_file_work(&mut file_remaining);

            let core: &CoreState = &self
                .io
                .core;
            let model_empty = core.file_and_format_owners_empty();
            if model_empty
                && core
                    .server_io()
                    .with_jobs(|jobs| jobs.is_empty())
                && !self.has_pending_file_done()
                && !self.has_pending_format_start()
                && !self.has_pending_job_request()
            {
                core.release_event_cleanups();
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "file, format, or job owners did not close before shutdown deadline",
                ));
            }

            tokio_task::yield_now().await;
            timeout_at(deadline, self.wait_for_progress())
                .await
                .map_err(|_| {
                    io::Error::new(
                        io::ErrorKind::TimedOut,
                        "file, format, or job owners did not close before shutdown deadline",
                    )
                })??;
        }
    }

    /// Releases the role's event cleanups once its owners have closed.
    ///
    /// Two records bracket the teardown. `before` is taken here while the driver still owns the census contributors.
    /// The last one, `after`, is recorded by the role itself once
    /// this driver and the role process are gone: asking "did shutdown release everything" from inside the driver
    /// would photograph the role while it is still holding the answer.
    pub(crate) fn shutdown(&mut self) {
        imp::record_shutdown_phase("before", || {
            self.io
                .resource_snapshot()
        });
        self.io
            .core
            .release_event_cleanups();
    }

    /// Publishes output, waits without domain borrows, then services the bounded role stages.
    /// Errors propagate at their original stage; retirement safe points bracket I/O dispatch.
    pub(crate) async fn process_turn(&mut self) -> io::Result<()> {
        for stage in PROCESS_TURN {
            self.run_process_stage(stage)
                .await?;
        }

        Ok(())
    }

    /// Executes one process step without changing its error or retirement boundary.
    async fn run_process_stage(&mut self, stage: ProcessStage) -> io::Result<()> {
        match stage {
            ProcessStage::PublishOutbox => self
                .io
                .peers
                .drain_outbox(),
            ProcessStage::Wait => {
                self.wait_for_progress()
                    .await?;
            }
            ProcessStage::BeginTurn => {
                self.scheduler
                    .begin_turn();

                // Timers armed during this turn are due relative to the instant the role woke;
                // domains never read the clock.
                self.io
                    .core
                    .turn_time()
                    .sample(Instant::now().into_std());
            }
            ProcessStage::Signals => {
                if self
                    .io
                    .process
                    .is_initialized()
                {
                    let callback = self
                        .io
                        .signal_callback
                        .expect("initialized process has no role signal callback");
                    let root = self
                        .io
                        .core
                        .shared_state();

                    self.dispatch_signal_turn(|io, signum| callback(&root, signum, io))?;
                }
            }
            ProcessStage::Peers => {
                self.dispatch_peer_turn();
            }
            ProcessStage::RetirePeers => self.retire_peers(),
        }

        Ok(())
    }

    /// Drives `proc_loop()` maintenance after each process turn, unless exit was requested.
    /// A nonzero callback ends the loop; post-maintenance retirement and outbox drain still run.
    pub(crate) async fn run_process<F>(&mut self, mut loopcb: F) -> io::Result<()>
    where
        F: FnMut(&mut Self) -> i32,
    {
        soma_log::log_debug!(
            "{} loop enter",
            LogBytes::new(
                self.io
                    .process
                    .name()
            )
        );
        while !self
            .io
            .process
            .exit_requested()
        {
            self.process_turn()
                .await?;
            let exit = self
                .io
                .process
                .exit_requested()
                || loopcb(self) != 0;
            self.retire_peers();
            self.io
                .peers
                .drain_outbox();
            if exit {
                break;
            }
        }
        soma_log::log_debug!(
            "{} loop exit",
            LogBytes::new(
                self.io
                    .process
                    .name()
            )
        );
        Ok(())
    }

    /// Drives turns until this peer drains or process exit is requested, with no internal timeout.
    /// Missing peers and terminal peers with pending output return `BrokenPipe`; exit may leave output.
    pub(crate) async fn flush_peer(&mut self, id: PeerId) -> io::Result<()> {
        loop {
            self.io
                .peers
                .drain_outbox();
            let Some(peer) = self
                .io
                .peers
                .peer(id)
            else {
                return Err(peer_ended_with_output());
            };
            if !peer.has_pending_output() {
                return Ok(());
            }
            if peer.is_terminal() {
                return Err(peer_ended_with_output());
            }
            if self
                .io
                .process
                .exit_requested()
            {
                return Ok(());
            }
            self.process_turn()
                .await?;
        }
    }

    /// Whether any peer still holds frames its socket has not accepted.
    pub(crate) fn has_pending_peer_output(&self) -> bool {
        self.io
            .peers
            .first_pending_peer()
            .is_some()
    }

    /// Drains accepted frames, then half-closes surviving peers without requesting process exit.
    /// Turn errors and terminal pending output propagate; half-close errors only notify the owner.
    pub(crate) async fn shutdown_peers(&mut self) -> io::Result<()> {
        // Dispatch can remove peers, so recheck the first pending output after every turn.
        loop {
            self.io
                .peers
                .drain_outbox();
            let Some(peer) = self
                .io
                .peers
                .first_pending_peer()
            else {
                break;
            };
            if peer.is_terminal() {
                return Err(peer_ended_with_output());
            }
            self.process_turn()
                .await?;
        }

        // Half-close failure dispatch can remove another peer; resolve stable identities each time.
        for id in self
            .io
            .peers
            .peer_ids()
        {
            if self
                .io
                .peers
                .shutdown_peer(id)
                .is_err()
            {
                self.dispatch_peer_message(id, None);
            }
        }
        Ok(())
    }

    /// Removes peers whose clients lost their senders, then retires resources outside dispatch.
    pub(crate) fn retire_peers(&mut self) {
        let mut index = 0;
        while let Some(id) = self
            .io
            .peers
            .peer_id_at(index)
        {
            // Removal swap-fills this slot, so only surviving peers advance the cursor.
            if !self.remove_if_client_lost(id) {
                index += 1;
            }
        }
        self.io
            .peers
            .retire_peers();
    }

    /// Who keeps peer `id`'s sender, and so receives its frames: this process's client role, or one server client.
    /// Upstream hands `proc_add_peer()` a dispatch callback and its argument; here the owners keep the peer instead.
    fn peer_holder(&self, id: PeerId) -> Option<PeerHolder> {
        if self
            .io
            .core
            .installed_client_role()
            .is_some_and(|role| role.peer_id() == id)
        {
            return Some(PeerHolder::ClientRole);
        }
        let clients = self
            .io
            .core
            .client_borrow();
        clients
            .with_clients(|clients| clients.client_with_peer(id))
            .map(PeerHolder::ServerClient)
    }

    /// A live peer nobody holds has lost its client (`ClientView::lost` drops the sender); remove it before its next
    /// service or retirement. Returns whether it was removed.
    fn remove_if_client_lost(&mut self, id: PeerId) -> bool {
        let live = self
            .io
            .peers
            .peer(id)
            .is_some();
        if !live
            || self
                .peer_holder(id)
                .is_some()
        {
            return false;
        }
        self.io
            .peers
            .remove_peer(id);
        true
    }

    /// Hands one frame, or the peer's end (`None`), synchronously to whoever holds the peer.
    fn dispatch_peer_message(&mut self, id: PeerId, message: Option<&mut PeerMessage>) {
        if self
            .io
            .peers
            .peer(id)
            .is_none()
        {
            return;
        }
        let root = self
            .io
            .core
            .shared_state();
        match self.peer_holder(id) {
            Some(PeerHolder::ClientRole) => client_dispatch(&root, message, self),
            Some(PeerHolder::ServerClient(client)) => {
                connection::dispatch::dispatch(root.command_borrow(), client, message, self.peers_mut());
            }
            // Its client is gone: nobody takes the frame, and the check below removes the peer.
            None => {}
        }
        self.remove_if_client_lost(id);
    }
}

/// The owner a peer's frames go to, found from whoever keeps the peer's sender.
#[derive(Clone, Copy)]
enum PeerHolder {
    /// This process is a client, and the peer is its connection to the server.
    ClientRole,
    /// The server client accepted on this peer.
    ServerClient(ClientKey),
}

/// Waits for a shutting-down stream's descriptor to close before delivering the terminal command continuation.
pub(crate) fn file_deliver_completion(core: &CoreState, key: ClientFileKey) {
    if !ClientFiles::new(core.client_borrow()).shutdown_ready(key) {
        core.enqueue_file_done(key);
        return;
    }
    file_operation::deliver_completion(core.command_borrow(), key);
}

fn peer_ended_with_output() -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, "peer ended with pending output")
}

/// One session report's share of a turn (upstream `proc_event_cb()`): dispatch every frame the session's read
/// completed, or end the peer. Socket writes are the I/O loop's; replies dispatch composes are staged and join the write
/// queue at the turn edge, so a reply and the `MSG_EXIT` client maintenance queues after it leave in one write.
///
/// Any dispatch may remove, kill or end this peer, so each step re-checks.
pub(crate) fn service_peer(id: PeerId, event: PeerEvent, driver: &mut RoleDriver) {
    if driver.remove_if_client_lost(id) {
        return;
    }
    let Some(peer) = driver
        .peers_mut()
        .peer(id)
    else {
        return;
    };
    if peer.is_terminal() {
        return;
    }
    if event == PeerEvent::Ended || !dispatch_frames(id, driver) {
        return end_peer(id, driver);
    }
    // A dispatch that made the peer bad without queueing a reply ends it now, before role maintenance runs; with output
    // queued, its session reports the end once that output is written.
    let drained_bad = driver
        .peers_mut()
        .peer(id)
        .is_some_and(|peer| peer.is_bad() && !peer.has_pending_output());
    if drained_bad {
        return end_peer(id, driver);
    }
    driver
        .peers_mut()
        .dispatched(id);
}

/// Dispatches every frame the last read completed while the peer still takes input. Returns `false` when the peer
/// has to end on a malformed frame, which upstream answers with a `NULL` dispatch.
fn dispatch_frames(id: PeerId, driver: &mut RoleDriver) -> bool {
    loop {
        match driver
            .peers_mut()
            .next_frame(id)
        {
            Ok(Some(message)) => dispatch_owned_message(id, message, driver),
            Ok(None) => break,
            Err(_) => return false,
        }
    }
    true
}

/// Offer one received message to this peer's dispatcher.
///
/// The role owns the message for exactly the length of the dispatch. A
/// consumer that keeps the descriptor it carried takes the witness out of the
/// message; whatever is still in the message when this returns belonged to
/// nobody, so dropping it here is the one real close.
/// Version checking precedes dispatch, as in upstream `proc_event_cb()`; rejected frames drop here too.
fn dispatch_owned_message(id: PeerId, mut message: PeerMessage, driver: &mut RoleDriver) {
    let header = message.header();
    soma_log::log_debug!("peer {id:?} message {}", header.message_type);
    if !driver
        .peers_mut()
        .check_version(id, header)
    {
        return;
    }
    driver.dispatch_peer_message(id, Some(&mut message));
}

/// The peer stops for good; its owner hears about it through a `None` dispatch.
fn end_peer(id: PeerId, driver: &mut RoleDriver) {
    if driver
        .peers_mut()
        .end_peer(id)
    {
        driver.dispatch_peer_message(id, None);
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Weak;

    use nix::sys::signal;
    use soma_id::model_key::{ClientKey, PaneKey, SessionKey};
    use soma_language::cmd_list::CmdList;
    use soma_server::client_loss::server_client_lost;
    use soma_server::server_borrow::ServerBorrow;
    use soma_tmux_ipc::message_type;
    use soma_ui::mode::list::mode_tree::ModeTree;

    /// A real prompt owns the command block; its weak reference observes release without a Drop callback.
    fn client_prompt_witness(core: &CoreState, client: ClientKey) -> Weak<CmdList> {
        use std::rc::Rc;

        use soma_queue::prepared_command::PreparedCommand;
        use soma_ui::prompt::continuation::{CommandPromptState, PromptContinuation};
        use soma_ui::prompt::prompt_kind::PromptKind;
        use soma_ui::status::prompt_spec::StatusPromptSpec;
        use soma_ui::status::view::StatusView;

        let clients = core.client_borrow();
        let commands = Rc::new(CmdList::new(
            clients
                .queue()
                .list_groups(),
            core.mux_borrow()
                .widths(),
        ));
        let witness = Rc::downgrade(&commands);
        let mut prepared = Box::<PreparedCommand>::default();
        prepared.set_commands(Some(commands));
        let continuation = PromptContinuation::CommandPrompt(CommandPromptState::new(
            prepared,
            Default::default(),
            PromptKind::PROMPT_TYPE_INVALID,
            None,
            Vec::new(),
            0,
            Vec::new(),
        ));
        let (_, fire) = StatusView::new(core.ui_borrow()).set_prompt(
            client,
            StatusPromptSpec {
                target: None,
                message: None,
                input: None,
                flags: Default::default(),
                kind: PromptKind::PROMPT_TYPE_INVALID,
            },
            continuation,
            None,
        );
        assert!(fire.is_none());
        witness
    }

    /// Keeps synchronous observer state in the injected root rather than in captured callbacks.
    fn record_trace(server: ServerBorrow<'_>, bytes: &[u8]) {
        let globals = server
            .mux()
            .globals();
        globals
            .global_options()
            .borrow_mut()
            .set_string(b"@trace", bytes, true);
    }

    /// Reads the observer transcript; no entry means no recipient has run yet.
    fn trace(server: ServerBorrow<'_>) -> Vec<u8> {
        let globals = server
            .mux()
            .globals();
        let options = globals
            .global_options()
            .borrow();
        options
            .get_only(b"@trace")
            .map_or_else(Vec::new, |entry| {
                entry
                    .required_string(b"@trace")
                    .to_vec()
            })
    }

    /// Starts a process-role fixture at the current protocol version.
    fn started_process(name: &[u8], mask: signal::SigSet) -> Process {
        Process::start(b"", name, mask, message_type::PROTOCOL_VERSION)
    }

    /// Installs real choose-client state on a linked pane without requiring an interactive command client.
    fn client_mode(core: &CoreState, session: SessionKey) -> (PaneKey, ModeTree) {
        use bstr::BString;
        use soma_cell::geometry::Size;
        use soma_format::pane_presentation_access::WINDOW_CLIENT_DEFAULT_FORMAT;
        use soma_mux::session::sessions::Sessions;
        use soma_server::pane_mode;
        use soma_ui::mode::client::client_mode_state::{
            ClientModeState, WINDOW_CLIENT_DEFAULT_COMMAND, WINDOW_CLIENT_DEFAULT_KEY_FORMAT,
            WINDOW_CLIENT_MENU_ITEMS, WINDOW_CLIENT_MODE,
        };
        use soma_ui::mode::descriptor::ModeInitArgs;
        use soma_ui::mode::modes::Modes;

        use crate::test_fixtures::pane;

        let pane = pane(
            core,
            Size {
                width: 80,
                height: 24,
            },
        );
        let window = core
            .mux_borrow()
            .with_registry(|registry| {
                registry
                    .pane(pane)
                    .unwrap()
                    .window_key()
                    .unwrap()
            });
        let sessions = Sessions::new(core.mux_borrow());
        let link = sessions
            .link_window(session, window, 0)
            .unwrap();
        sessions.commit_current(session, Some(link));
        assert!(pane_mode::enter(
            core.server_borrow(),
            pane,
            None,
            &WINDOW_CLIENT_MODE,
            |context, _| {
                let tree = ModeTree::for_mode::<ClientModeState>(context, None, &WINDOW_CLIENT_MENU_ITEMS);
                context.install_state(
                    ClientModeState::new(
                        tree.clone(),
                        Vec::new(),
                        BString::from(WINDOW_CLIENT_DEFAULT_FORMAT),
                        BString::from(WINDOW_CLIENT_DEFAULT_KEY_FORMAT),
                        BString::from(WINDOW_CLIENT_DEFAULT_COMMAND),
                        false,
                        false,
                    ),
                    false,
                );
                tree.rebuild(context.ui());
                true
            },
            ModeInitArgs {
                item: None,
                target: None,
                arguments: None
            },
            false,
        ));
        let tree = Modes::new(core.ui_borrow())
            .with_current(pane, |context| {
                let state = context.state::<ClientModeState>();
                state
                    .borrow()
                    .tree()
                    .clone()
            })
            .expect("choose-client state was installed");
        (pane, tree)
    }

    /// Losing a row-only client queues it once on rebuild and reclaims only at the driver boundary.
    #[test]
    fn lost_client_row_pin_is_reclaimed_at_driver_boundary_without_leaks() {
        use std::os::unix::net::UnixStream;

        use nix::sys::signal;
        use soma_client::client_flags::ClientFlags;
        use soma_runtime::runtime_startup;
        use soma_server::pane_mode;

        use crate::core::test_support;
        use crate::test_fixtures::clients::session;
        use crate::test_fixtures::{connect_client, finish_loading};

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = test_support::test_core();
        let core = owner.shared_state();
        let session = session(&core, b"lost-rows");
        let mut driver = RoleDriver::start(owner).unwrap();
        driver.install_process(started_process(b"row-client-loss", signal::SigSet::empty()), |_, _, _| {});
        finish_loading(core.command_borrow(), &mut driver.io_context());
        let (pane, tree) = client_mode(&core, session);
        let clients = core.client_borrow();
        let baseline_clients = clients.with_clients(|clients| {
            clients
                .clients()
                .count()
        });
        for with_rows in [false, true] {
            let (socket, _remote) = UnixStream::pair().unwrap();
            let key = connect_client(&core, &mut driver, socket.into());
            clients.with_registry_and_clients_mut(|models, clients| {
                let client = clients
                    .client_mut(key)
                    .unwrap();
                client.set_session(models.session(session));
                client.apply_flags(ClientFlags::ATTACHED, ClientFlags::empty());
            });
            let snapshot = if with_rows {
                tree.rebuild(core.ui_borrow());
                Some(tree.current_item())
            } else {
                None
            };
            server_client_lost(core.server_borrow(), key);
            server_client_lost(core.server_borrow(), key);
            assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(usize::from(with_rows)));
            if with_rows {
                assert_eq!(core.deferred_free_turn_cutoff(10), 0);
                tree.rebuild(core.ui_borrow());
            }
            driver.retire_peers();
            assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(0));
            assert_eq!(core.deferred_free_turn_cutoff(10), 1);
            driver.dispatch_deferred_frees();
            assert!(clients.with_clients(|clients| {
                clients
                    .client(key)
                    .is_none()
            }));
            assert_eq!(
                clients.with_clients(|clients| clients
                    .clients()
                    .count()),
                baseline_clients
            );
            drop(snapshot);
            assert_eq!(driver.dispatch_deferred_free_turn(|_, _| panic!("client reclaimed twice")), 0);
        }
        pane_mode::reset_pane(core.server_borrow(), pane);
    }

    mod cleanup {
        use soma_config::option_monitor::OptionMonitor;
        use soma_config::options::schema::OptionScope;
        use soma_events::events_borrow;
        use soma_events::hooks::hook_monitor::HookMonitor;
        use soma_events::hooks::hooks::{HookMonitorSpec, Hooks};
        use soma_events::monitor::monitor_ref::MonitorRef;
        use soma_events::monitor::monitor_timer::MonitorTimer;
        use soma_events::monitor::subscription::{MonitorNotifyFlags, MonitorTargetKind};
        use soma_id::model_key::{HookMonitorKey, MonitorKey};
        use soma_id::resolved_target::ResolvedTarget;

        use crate::core::test_support::test_core;
        use crate::driver::{RoleDriver, run_role};

        /// A global hook monitor with a live subscription and event sink.
        fn add_monitor(events: events_borrow::EventsBorrow<'_>) -> HookMonitorKey {
            Hooks::new(events).add_monitor(
                HookMonitorSpec {
                    name: b"@cleanup",
                    kind: MonitorTargetKind::MONITOR_SESSION,
                    id: -1,
                    format: b"value",
                    flags: MonitorNotifyFlags::empty(),
                },
                ResolvedTarget::ZEROED,
                None,
                OptionScope::SESSION,
                true,
            );
            let globals = events
                .mux()
                .globals();
            let options = globals
                .global_session_options()
                .borrow();
            let entry = options
                .get_only(b"@cleanup")
                .unwrap();
            entry
                .monitor()
                .unwrap()
                .key()
        }

        fn set_key(events: events_borrow::EventsBorrow<'_>, registration: HookMonitorKey) -> MonitorKey {
            HookMonitor::new(events.hook_monitors(), &OptionMonitor::new(registration))
                .unwrap()
                .key()
                .unwrap()
        }

        fn assert_released(
            events: events_borrow::EventsBorrow<'_>,
            registration: HookMonitorKey,
            key: MonitorKey,
        ) {
            assert!(HookMonitor::new(events.hook_monitors(), &OptionMonitor::new(registration)).is_none());
            // A removed monitor cannot accept a new subscription or rearm its deadline.
            MonitorRef::new(events.monitors(), key).subscribe(
                b"after-removal",
                MonitorTargetKind::MONITOR_SESSION,
                -1,
                b"value",
                MonitorNotifyFlags::empty(),
            );
            assert!(
                !events
                    .monitors()
                    .timers()
                    .is_armed(key, MonitorTimer::Subscriptions)
            );
        }

        /// Given a live hook monitor, when shutdown runs, then its sink, set and deadline are drained.
        #[test]
        fn shutdown_drains_monitors_before_releasing_the_root() {
            run_role(|| async {
                // Given
                let owner = test_core();
                let core = owner.shared_state();
                let mut driver = RoleDriver::start(owner).unwrap();
                let (state, key) = {
                    let events = core.events_borrow();
                    let state = add_monitor(events);
                    (state, set_key(events, state))
                };

                // When
                driver.shutdown();

                // Then
                let events = core.events_borrow();
                assert_released(events, state, key);
                assert!(
                    events
                        .hook_monitors()
                        .keys()
                        .is_empty()
                );
                assert!(
                    !events
                        .monitors()
                        .timers()
                        .is_armed(key, MonitorTimer::Subscriptions)
                );
            })
            .unwrap();
        }
    }

    use std::io::{ErrorKind, Read, Write};
    use std::os::unix::net::UnixStream as StdUnixStream;
    use std::time::Duration;

    use nix::sys::signal::{Signal as NixSignal, raise};
    use rustix::process::Signal;
    use soma_control::control_clients::ControlClients;
    use soma_test_harness::child_test::run_isolated_child;
    use tokio::time::timeout;

    use super::*;

    const SIGNAL_CHILD_ENV: &str = "SOMA_WP3B_ROLE_SIGNAL_CHILD";
    const SIGNAL_CHILD_TEST: &str = "driver::tests::role_driver_signal_child";
    #[test]
    fn active_format_shutdown_fences_job_and_releases_owner() {
        run_isolated_child(
            "SOMA_WP8_FORMAT_SHUTDOWN_CHILD",
            "driver::tests::active_format_shutdown_fences_job_and_releases_owner_child",
        );
    }

    #[test]
    fn active_format_shutdown_fences_job_and_releases_owner_child() {
        use std::env;

        use rustix::io as rustix_io;
        use rustix::process::{WaitOptions, wait};
        use soma_environ::environment::Environment;
        use soma_format::format_tree::{FormatFlags, FormatTree};
        use soma_format::jobs::cache_identity::FormatTag;
        use tokio::time::sleep;

        use crate::core::test_support;

        if env::var_os("SOMA_WP8_FORMAT_SHUTDOWN_CHILD").is_none() {
            return;
        }
        let owner = test_support::test_core();
        let globals = owner
            .mux_borrow()
            .globals();
        *globals
            .global_environment()
            .borrow_mut() = Environment::default();
        owner.set_socket_path(
            b"/data/Work/JackDrogon/Code/Soma/_ref/tmp/soma-format-job-test"
                .as_slice()
                .into(),
        );
        assert!(
            !owner
                .client_borrow()
                .config()
                .is_finished()
        );
        run_role(|| async move {
            let root = owner.shared_state();
            let core = root.as_ref();
            let mut driver = RoleDriver::start(owner).expect("failed to start format shutdown driver");
            let mut tree =
                FormatTree::new(core.format_borrow(), None, None, FormatTag::None, FormatFlags::empty());
            let _ = tree.expand(b"#(sleep 30)");
            let mut remaining = driver.format_start_turn_cutoff();
            assert_eq!(remaining, 1, "format expansion did not request a job");
            driver.dispatch_format_starts(&mut remaining);
            assert_eq!(
                driver
                    .io_context()
                    .with_jobs(|jobs| jobs
                        .ids()
                        .len()),
                1,
                "active format job did not start"
            );
            timeout(Duration::from_secs(3), driver.close_pending_owners())
                .await
                .expect("format owner shutdown exceeded test deadline")
                .expect("format owner shutdown failed");
            core.format_borrow()
                .jobs()
                .with_registry(|jobs| {
                    assert_eq!(
                        jobs.format_job_keys_all()
                            .count(),
                        0
                    )
                });
            let reap_deadline = Instant::now() + Duration::from_secs(2);
            loop {
                match wait(WaitOptions::NOHANG).map_err(io::Error::from) {
                    Ok(Some((_, status))) if status.exited() || status.signaled() => break,
                    Err(error) if error.raw_os_error() == Some(rustix_io::Errno::CHILD.raw_os_error()) => break,
                    Ok(None) => {}
                    other => panic!("format child reap failed: {other:?}"),
                }
                assert!(Instant::now() < reap_deadline, "format child did not exit after close");
                sleep(Duration::from_millis(10)).await;
            }
            driver.shutdown();
        })
        .expect("failed to create format shutdown runtime");
    }

    /// C server-client.c:400,408 frees TTY before final unref; Rust currently waits for close before Closed.
    #[test]
    fn repeated_terminal_loss_waits_for_native_close_before_closed_notice_and_reclaim() {
        use std::future::Future;
        use std::os::unix::net::UnixStream;
        use std::pin::pin;
        use std::task::{Context, Poll, Waker};

        use soma_cell::geometry::Size;
        use soma_client::client_flags::ClientFlags;
        use soma_client::client_messages::ClientIdentify;
        use soma_client::client_view::ClientView;
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;
        use soma_handlers::table;
        use soma_mux::deferred_free::DeferredFree;
        use soma_resource::kind::{Pty, Tty};
        use soma_resource::port::Read;
        use soma_runtime::runtime_startup;
        use soma_runtime::stream::blocking_fd_stream::BlockingFdStream;
        use soma_server::event_dispatch::SinkExecutor;
        use soma_server::server_borrow::ServerBorrow;
        use soma_server::{client_lifecycle, client_loop, event_dispatch};

        use crate::core::test_support;
        use crate::test_fixtures::{self, connect_client};

        fn observe(server: ServerBorrow<'_>, notification: &Notification) {
            let key = notification
                .data()
                .client_key(b"client")
                .unwrap();
            let view = ClientView::new(server.clients(), key);
            assert!(view.read(|client| {
                client
                    .tty()
                    .native()
                    .is_closed()
            }));
            assert!(!view.begin_teardown(), "teardown must already be latched before notification");
            assert!(view.read(|client| {
                client
                    .peer_id()
                    .is_some()
            }));
            server
                .mux()
                .with_registry_and_pane_process(|registry, processes| {
                    let pane = registry
                        .first_pane_key()
                        .unwrap();
                    let record = processes
                        .get(pane)
                        .unwrap();
                    let port = record
                        .io()
                        .pty_port()
                        .unwrap();
                    let mut reading = pin!(port.read());
                    let mut cx = Context::from_waker(Waker::noop());
                    assert!(
                        reading
                            .as_mut()
                            .poll(&mut cx)
                            .is_pending()
                    );

                    let mut io_loop = pin!(port.io_loop());
                    assert!(
                        io_loop
                            .as_mut()
                            .poll(&mut cx)
                            .is_pending()
                    );

                    assert!(matches!(
                        reading
                            .as_mut()
                            .poll(&mut cx),
                        Poll::Ready(Ok(Read::Eof))
                    ));
                });
            server_client_lost(server, key);
            record_trace(server, b"closed");
        }
        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            observe,
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let root = test_support::tables_core(&table::EXECUTOR, &SINKS);
        let core = root.shared_state();
        let clients = core.client_borrow();
        test_fixtures::initialize_options(core.mux_borrow());
        let mut driver = RoleDriver::start(root).unwrap();
        let (socket, _peer) = UnixStream::pair().unwrap();
        let key = connect_client(&core, &mut driver, socket.into());
        let (terminal, terminal_peer) = UnixStream::pair().unwrap();
        terminal_peer
            .set_nonblocking(true)
            .unwrap();
        // Store the peer in a real pane so the synchronous recipient can witness its EOF.
        let witness = test_fixtures::pane(&core, Size::default());
        let pty = core
            .mux_borrow()
            .streams()
            .io()
            .open::<Pty>(Box::new(BlockingFdStream::new(terminal_peer.into())));
        let mux = core.mux_borrow();
        core.mux_borrow()
            .with_pane_process_mut(witness, |record| {
                record
                    .io_mut()
                    .install_pty(
                        pty,
                        mux.streams()
                            .gates(),
                    );
            });
        let stream = core
            .mux_borrow()
            .streams()
            .io()
            .open::<Tty>(Box::new(BlockingFdStream::new(terminal.into())));
        let view = ClientView::new(clients, key);
        let identity = ClientIdentify::new(clients, key);
        identity.ttyname(b"terminal-loss");
        let _ = identity.finish();
        view.update(|client| {
            client.apply_flags(ClientFlags::TERMINAL, ClientFlags::empty());
            client
                .tty_mut()
                .native_mut()
                .register(stream);
        });
        Events::new(
            core.events_borrow()
                .dispatch(),
        )
        .add_sink(b"client-closed", SinkKind::HookEvent);

        server_client_lost(core.server_borrow(), key);
        server_client_lost(core.server_borrow(), key);

        assert!(view.read(|client| {
            client
                .flags()
                .contains(ClientFlags::DEAD)
        }));
        assert!(clients.with_clients(|clients| {
            clients
                .client_keys()
                .contains(&key)
        }));
        assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(1));
        assert_eq!(core.deferred_free_turn_cutoff(64), 0);
        assert!(trace(core.server_borrow()).is_empty());
        driver.dispatch_client_deadlines();
        client_loop::server_client_loop(core.server_borrow());
        assert_eq!(trace(core.server_borrow()), b"closed");
        assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(0));
        let mut cutoff = core.deferred_free_turn_cutoff(64);
        assert_eq!(core.pop_deferred_free(&mut cutoff), Some(DeferredFree::Client(key)));
        assert_eq!(core.pop_deferred_free(&mut cutoff), None);
        client_lifecycle::free_deferred(core.server_borrow(), key);
        assert!(!clients.with_clients(|clients| {
            clients
                .client(key)
                .is_some()
        }));
    }

    /// C server-client.c:392 clears waits before notices; Rust currently defers the C :393 queue drain.
    #[test]
    fn loss_unblocks_waits_before_notices_without_running_the_queue_inline() {
        use std::os::unix::net::UnixStream;

        use soma_client::client_flags::ClientFlags;
        use soma_client::client_messages::ClientIdentify;
        use soma_client::client_view::ClientView;
        use soma_client::exit_reply::ExitReply;
        use soma_command::queue::queues::cmdq_next;
        use soma_control::transport::control_stdio::{ControlInput, ControlOutput};
        use soma_error::error::ClientError;
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;
        use soma_handlers::table;
        use soma_mux::deferred_free::DeferredFree;
        use soma_queue::queue_item_batch::{cmdq_get_command, cmdq_get_error};
        use soma_queue::queue_owner::QueueOwner;
        use soma_runtime::runtime_startup;
        use soma_server::event_dispatch::SinkExecutor;
        use soma_server::server_borrow::ServerBorrow;
        use soma_server::{client_lifecycle, event_dispatch};

        use crate::core::test_support;
        use crate::test_fixtures::{self, connect_client, parser};

        fn observe(server: ServerBorrow<'_>, notification: &Notification) {
            let key = notification
                .data()
                .client_key(b"client")
                .unwrap();
            let clients = server.clients();
            // Loss releases every wait-for record (sending to its command) before any notice fires.
            let has_released_waits = server
                .wait()
                .with_records_mut(|state| {
                    state
                        .waiting_items(b"loss-channel")
                        .is_empty()
                        && state
                            .event_waiters(b"client-detached")
                            .is_empty()
                        && state
                            .event_waiters(b"client-closed")
                            .is_empty()
                });
            assert!(has_released_waits, "loss must release waits before its notice");
            assert!(
                clients.with_clients(|clients| matches!(
                    clients
                        .client(key)
                        .unwrap()
                        .exit_reply(),
                    ExitReply::Exit {
                        status: 0,
                        ..
                    }
                )),
                "loss drained the queue before its notice"
            );
            assert!(!clients.with_clients(|clients| {
                clients
                    .client_keys()
                    .contains(&key)
            }));
            server_client_lost(server, key);
            record_trace(server, notification.name());
        }
        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            observe,
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let root = test_support::tables_core(&table::EXECUTOR, &SINKS);
        let core = root.shared_state();
        let clients = core.client_borrow();
        test_fixtures::initialize_options(core.mux_borrow());
        let mut driver = RoleDriver::start(root).unwrap();
        test_fixtures::finish_loading(core.command_borrow(), &mut driver.io_context());
        for command in
            [b"wait-for loss-channel".as_slice(), b"wait-for -E client-detached", b"wait-for -E client-closed"]
        {
            let (socket, _peer) = UnixStream::pair().unwrap();
            let key = connect_client(&core, &mut driver, socket.into());
            let view = ClientView::new(clients, key);
            let identity = ClientIdentify::new(clients, key);
            identity.ttyname(b"waiting-client");
            let _ = identity.finish();
            view.update(|client| {
                client.apply_flags(ClientFlags::CONTROL | ClientFlags::ATTACHED, ClientFlags::empty());
            });
            ControlClients::new(core.control_borrow())
                .context(key)
                .start(ControlInput::Missing, ControlOutput::Unavailable);
            core.mux_borrow()
                .globals()
                .global_options()
                .borrow_mut()
                .set_string(b"@trace", b"", false);
            // Register observers before the real wait handler installs its event sink.
            let mut observers = Vec::new();
            for name in [b"client-detached".as_slice(), b"client-closed"] {
                observers.push(
                    Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .add_sink(name, SinkKind::HookEvent),
                );
            }
            let list = parser::parse(core.command_borrow(), command, None).unwrap();
            clients
                .admission()
                .append(Some(key), cmdq_get_command(list, None));
            clients
                .admission()
                .append(Some(key), cmdq_get_error(ClientError::ConnectionReadOnly.into()));
            assert_eq!(cmdq_next(core.command_borrow(), Some(key), &mut driver.io_context()), 1);
            assert_eq!(
                clients
                    .queue()
                    .running(QueueOwner::Client(key)),
                None
            );

            server_client_lost(core.server_borrow(), key);
            server_client_lost(core.server_borrow(), key);

            assert_eq!(trace(core.server_borrow()), b"client-detachedclient-closed");
            assert!(clients.with_clients(|clients| matches!(
                clients.client(key).unwrap().exit_reply(),
                ExitReply::Exit { status: 0, .. }
            )));
            for observer in observers {
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .remove_sink(observer);
            }
            assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(2));
            // The released wait finishes and the queued error callback fires: both count as progress.
            assert_eq!(cmdq_next(core.command_borrow(), Some(key), &mut driver.io_context()), 2);
            assert!(
                clients.with_clients(|clients| matches!(
                    clients
                        .client(key)
                        .unwrap()
                        .exit_reply(),
                    ExitReply::Exit {
                        status: 1,
                        ..
                    }
                )),
                "lost-client continuation must execute"
            );
            assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(0));
            let mut cutoff = core.deferred_free_turn_cutoff(64);
            assert_eq!(core.pop_deferred_free(&mut cutoff), Some(DeferredFree::Client(key)));
            assert_eq!(core.pop_deferred_free(&mut cutoff), None);
            client_lifecycle::free_deferred(core.server_borrow(), key);
            assert!(!clients.with_clients(|clients| {
                clients
                    .client(key)
                    .is_some()
            }));
        }
        driver.shutdown();
    }

    mod tty_dispatch {
        /// tmux's tty read callback loses the client at terminal EOF: the reader in the TTY phase marks the client
        /// dead, and with the peer's EOF in the same turn only the driver's close permits prompt teardown and the
        /// final unpin.
        #[test]
        fn terminal_eof_and_peer_eof_keep_the_owner_pinned_until_the_driver_closes() {
            use std::os::unix::net::UnixStream;
            use std::time::Duration;

            use soma_client::client_flags::ClientFlags;
            use soma_client::client_view::ClientView;
            use soma_mux::deferred_free::DeferredFree;
            use soma_resource::kind::Tty;
            use soma_runtime::runtime_startup;
            use soma_runtime::stream::tty_stream::TtyStream;
            use soma_server::client_lifecycle;
            use soma_server::client_loop::server_client_loop;
            use soma_tty::client_tty::tty_native::TtyStart;
            use tokio::task::LocalSet;
            use tokio::time::timeout;

            use super::client_prompt_witness;
            use crate::core::test_support as core_test_support;
            use crate::phases::TTY;
            use crate::test_fixtures::{self, connect_client};
            use crate::tty_session::TtySession;
            use crate::{connection, driver};

            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let local = LocalSet::new();
            let _local = local.enter();
            let root = core_test_support::test_core();
            let core = root.shared_state();
            let clients = core.client_borrow();
            test_fixtures::initialize_options(core.mux_borrow());
            let mut driver = driver::RoleDriver::start(root).unwrap();
            let (socket, _peer) = UnixStream::pair().unwrap();
            let key = connect_client(&core, &mut driver, socket.into());
            let (terminal, terminal_peer) = UnixStream::pair().unwrap();
            let stream = core
                .mux_borrow()
                .streams()
                .io()
                .open::<Tty>(Box::new(TtyStream::new(terminal.into()).unwrap()));
            let view = ClientView::new(clients, key);
            view.update(|client| {
                client.apply_flags(ClientFlags::TERMINAL, ClientFlags::empty());
                let tty = client.tty_mut();
                tty.native_mut()
                    .register(stream);
                tty.request_start();
                assert_eq!(tty.start_stream(), TtyStart::Started);
            });
            TtySession::start_all(&core);
            let ui = core.ui_borrow();
            let prompt = client_prompt_witness(&core, key);

            // The terminal's other end goes away; its reader reports the loss from the TTY phase.
            drop(terminal_peer);
            let is_dead = || {
                view.read(|client| {
                    client
                        .flags()
                        .contains(ClientFlags::DEAD)
                })
            };
            runtime
                .block_on(local.run_until(timeout(Duration::from_secs(2), async {
                    while !is_dead() {
                        driver
                            .process_turn()
                            .await
                            .unwrap();
                        driver.drain_phase(TTY);
                    }
                })))
                .expect("the terminal reader never reported the loss");
            connection::dispatch::dispatch(core.command_borrow(), key, None, driver.peers_mut());

            clients.with_clients(|clients| {
                let client = clients
                    .client(key)
                    .unwrap();
                assert!(
                    client
                        .flags()
                        .contains(ClientFlags::DEAD)
                );
                assert!(
                    !client
                        .tty()
                        .native()
                        .is_closed()
                );
                assert!(
                    ui.with_client_view(key, |view| view
                        .prompt()
                        .is_some())
                        .unwrap()
                );
                assert!(
                    clients
                        .client_keys()
                        .contains(&key)
                );
                assert_eq!(clients.client_pins(key), Some(1));
            });
            assert_eq!(core.deferred_free_turn_cutoff(64), 0);
            assert!(
                prompt
                    .upgrade()
                    .is_some()
            );

            driver.dispatch_client_deadlines();
            server_client_loop(core.server_borrow());

            assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(0));
            assert!(!clients.with_clients(|clients| {
                clients
                    .client_keys()
                    .contains(&key)
            }));
            assert!(view.read(|client| {
                let native = client
                    .tty()
                    .native();
                native.is_closed()
                    && native
                        .port()
                        .is_none()
            }));
            assert!(
                prompt
                    .upgrade()
                    .is_none()
            );
            let mut cutoff = core.deferred_free_turn_cutoff(64);
            assert_eq!(core.pop_deferred_free(&mut cutoff), Some(DeferredFree::Client(key)));
            client_lifecycle::free_deferred(core.server_borrow(), key);
        }
    }

    mod owner_teardown {
        /// Owner resources must be released before a prompt capture can reenter.
        #[test]
        fn dropping_a_client_owner_releases_control_descriptors_term_and_key_table_before_prompt() {
            use std::io::{ErrorKind, Read};
            use std::os::unix::net::UnixStream;
            use std::rc::Rc;

            use bstr::BString;
            use soma_client::client_messages::ClientIdentify;
            use soma_client::client_view;
            use soma_client::client_view::ClientView;
            use soma_control::control_clients::ControlClients;
            use soma_control::transport::control_stdio::{ControlInput, ControlOutput};
            use soma_key::key::Key;
            use soma_language::cmd_list::CmdList;
            use soma_resource::kind::Fd;
            use soma_resource_probe::witness::descriptor::Descriptor;
            use soma_runtime::runtime_startup;

            use super::client_prompt_witness;
            use crate::core::test_support;
            use crate::driver;
            use crate::test_fixtures::{self, connect_client};

            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let root = test_support::test_core();
            let core = root.shared_state();
            let clients = core.client_borrow();
            let mux = core.mux_borrow();
            test_fixtures::initialize_options(mux);
            let mut driver = driver::RoleDriver::start(root).unwrap();
            let (socket, _peer) = UnixStream::pair().unwrap();
            let key = connect_client(&core, &mut driver, socket.into());
            let client = ClientView::new(clients, key);
            let mut probes = Vec::new();
            // The first pair becomes control-mode streams; the second stays identified on the client.
            for _ in 0..2 {
                let (stdin, stdin_peer) = UnixStream::pair().unwrap();
                let (stdout, stdout_peer) = UnixStream::pair().unwrap();
                probes.extend([stdin_peer, stdout_peer]);
                if probes.len() == 2 {
                    let input = test_fixtures::open_stream::<Fd>(&core, stdin.into());
                    let output = test_fixtures::open_stream::<Fd>(&core, stdout.into());
                    ControlClients::new(core.control_borrow())
                        .context(key)
                        .start(ControlInput::Stream(input), ControlOutput::Stream(output));
                    continue;
                }
                let identify = ClientIdentify::new(clients, key);
                identify.stdin(Some(Descriptor::owned(stdin.into())));
                identify.stdout(Some(Descriptor::owned(stdout.into())));
            }
            for probe in &mut probes {
                probe
                    .set_nonblocking(true)
                    .unwrap();
                assert_eq!(
                    probe
                        .read(&mut [0])
                        .unwrap_err()
                        .kind(),
                    ErrorKind::WouldBlock
                );
            }
            let term = test_fixtures::create_term(
                &core,
                key,
                b"owner-drop",
                &[BString::from(b"clear=clear"), BString::from(b"cup=cursor")],
            )
            .unwrap();
            let term_id = term
                .term_id()
                .unwrap();
            client.update(|client| {
                client
                    .tty_mut()
                    .install_term(term)
            });
            let commands = Rc::new(CmdList::new(
                clients
                    .queue()
                    .list_groups(),
                mux.widths(),
            ));
            let command_lease = Rc::downgrade(&commands);
            clients
                .bindings()
                .add(
                    core.format_borrow()
                        .characters(),
                    b"owner-drop",
                    Key::from_char('x'),
                    None,
                    false,
                    Some(commands.clone()),
                );
            client.set_key_table(Some(b"owner-drop"));

            let prompt = client_prompt_witness(&core, key);
            clients.with_clients_mut(|clients| {
                assert!(clients.detach_client(key));
            });
            client.release();
            assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(0));
            // Removing a table resets active clients only; the detached owner keeps its last lease.
            client_view::remove_key_table(clients, b"owner-drop");
            assert_eq!(command_lease.strong_count(), 2, "detached owner did not retain its binding");
            assert!(
                clients
                    .tty()
                    .terms_newest_first()
                    .contains(&term_id)
            );
            assert!(
                prompt
                    .upgrade()
                    .is_some()
            );

            driver.dispatch_deferred_frees();

            assert!(clients.with_clients(|clients| {
                clients
                    .client(key)
                    .is_none()
            }));
            for probe in &mut probes {
                assert_eq!(
                    probe
                        .read(&mut [0])
                        .unwrap(),
                    0
                );
            }
            assert!(
                !clients
                    .tty()
                    .terms_newest_first()
                    .contains(&term_id)
            );
            assert_eq!(Rc::strong_count(&commands), 1, "client retained its key table");
            assert!(
                prompt
                    .upgrade()
                    .is_none()
            );
        }
    }

    mod exit_requests {
        /// Forced exit preserves raw wire reasons until teardown and does not rearm its deadline.
        #[test]
        fn forced_exit_bypasses_control_and_file_drain_without_rearming_or_consuming_the_reason() {
            use std::time::Duration;

            use bstr::BString;
            use soma_client::client::Client;
            use soma_client::client_flags::ClientFlags;
            use soma_client::client_timer::ClientTimer;
            use soma_client::client_view::ClientView;
            use soma_client::exit_reply::{DetachMode, ExitReply};
            use soma_client::file::client_file_registry::FileScope;
            use soma_client::file::client_files::{ClientFiles, FileWriteMode};
            use soma_control::control_clients::ControlClients;
            use soma_mux::deferred_free::DeferredFree;
            use soma_tmux_ipc::frame;
            use soma_tmux_ipc::message_type::MessageType;

            use super::client_prompt_witness;
            use crate::test_fixtures::{self, connect_client};

            /// Reads one completely flushed peer frame without depending on UTF-8 or C-string decoding.
            fn read_exit_frame(peer: &mut UnixStream) -> (u32, Vec<u8>) {
                use std::io::Read;

                let mut header = [0; frame::WIRE_HEADER_LEN];
                peer.read_exact(&mut header)
                    .unwrap();
                let message_type = u32::from_ne_bytes(
                    header[..4]
                        .try_into()
                        .unwrap(),
                );
                let length = u32::from_ne_bytes(
                    header[4..8]
                        .try_into()
                        .unwrap(),
                ) as usize;
                assert!(length >= header.len());
                let mut payload = vec![0; length - header.len()];
                peer.read_exact(&mut payload)
                    .unwrap();
                (message_type, payload)
            }

            use std::io::{ErrorKind, Read};
            use std::os::unix::net::UnixStream;

            use soma_control::transport::control_stdio::{ControlInput, ControlOutput};
            use soma_resource::kind::Fd;
            use soma_server::{client_lifecycle, client_loop, client_loss};
            use tokio::time;

            use crate::core::test_support;
            use crate::driver;
            use crate::role_timers::RoleDue;

            driver::run_role(|| async {
                let root = test_support::test_core();
                let core = root.shared_state();
                let clients = core.client_borrow();
                let control = core.control_borrow();
                let controls = ControlClients::new(control);
                let store = control.store();
                test_fixtures::initialize_options(core.mux_borrow());
                let mut driver = driver::RoleDriver::start(root).unwrap();
                for expected in [
                    ExitReply::Exit {
                        status: 7,
                        message: Some(BString::from(b"reason-\xff")),
                    },
                    ExitReply::Detach {
                        mode: DetachMode::KillParent,
                        session: BString::from(b"session-\xfe"),
                    },
                    ExitReply::Shutdown,
                ] {
                    let (socket, mut peer) = UnixStream::pair().unwrap();
                    peer.set_nonblocking(true)
                        .unwrap();
                    let key = connect_client(&core, &mut driver, socket.into());
                    let view = ClientView::new(clients, key);
                    let peer_id = view
                        .read(Client::peer_id)
                        .unwrap();
                    ClientFiles::new(clients).write(
                        Some(key),
                        b"/pending-exit",
                        FileWriteMode::Truncate,
                        b"file bytes\xff",
                        false,
                    );
                    let file = ClientFiles::new(clients).keys(FileScope::Client(key))[0];
                    assert_eq!(ClientFiles::new(clients).pending_bytes(file), 11);
                    time::timeout(Duration::from_secs(2), driver.flush_peer(peer_id))
                        .await
                        .unwrap()
                        .unwrap();
                    assert_eq!(read_exit_frame(&mut peer).0, u32::from(MessageType::MSG_WRITE_OPEN));
                    let (control_stdout, _control_peer) = UnixStream::pair().unwrap();
                    let output = test_fixtures::open_stream::<Fd>(&core, control_stdout.into());
                    view.update(|client| {
                        client.apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
                        client.set_exit_status(7);
                        client.exit_with_message(BString::from(b"reason-\xff"));
                        match &expected {
                            ExitReply::Exit {
                                ..
                            } => {}
                            ExitReply::Detach {
                                mode,
                                session,
                            } => {
                                client.request_detach(*mode, session.clone());
                            }
                            ExitReply::Shutdown => client.request_shutdown_exit(),
                        }
                    });
                    controls
                        .context(key)
                        .start(ControlInput::Missing, ControlOutput::Stream(output));
                    controls
                        .context(key)
                        .write_fmt(|line| line.bytes(b"control bytes\xff"));
                    assert!(
                        !store
                            .state(key)
                            .unwrap()
                            .all_done()
                    );
                    let prompt = client_prompt_witness(&core, key);

                    client_loop::server_client_loop(core.server_borrow());
                    let revision = core.deadline_revision_cutoff();
                    assert!(
                        core.client_borrow()
                            .timers()
                            .is_armed(key, ClientTimer::Exit)
                    );
                    client_loop::server_client_loop(core.server_borrow());
                    assert_eq!(core.deadline_revision_cutoff(), revision);
                    // Independently exercise the file wait with the already-armed deadline.
                    view.update(|client| client.apply_flags(ClientFlags::empty(), ClientFlags::CONTROL));
                    client_loop::server_client_loop(core.server_borrow());
                    assert_eq!(core.deadline_revision_cutoff(), revision);
                    assert!(!view.read(|client| {
                        client
                            .flags()
                            .contains(ClientFlags::EXITED)
                    }));
                    view.update(|client| client.apply_flags(ClientFlags::CONTROL, ClientFlags::empty()));

                    let Some(RoleDue::Client(due)) = core.pop_due(
                        core.turn_time()
                            .now()
                            + Duration::from_secs(60),
                        revision,
                    ) else {
                        panic!("blocked exit must own a deadline");
                    };
                    assert_eq!(due.owner, key);
                    assert_eq!(due.kind, ClientTimer::Exit);
                    client_loop::server_client_handle_deadline(core.server_borrow(), key, due);

                    assert!(view.read(|client| {
                        client
                            .flags()
                            .contains(ClientFlags::EXITED)
                    }));
                    view.read(|client| assert_eq!(client.exit_reply(), &expected));
                    assert_eq!(ClientFiles::new(clients).pending_bytes(file), 11);
                    assert!(
                        !store
                            .state(key)
                            .unwrap()
                            .all_done()
                    );
                    let exit_revision = core.deadline_revision_cutoff();
                    client_loop::server_client_loop(core.server_borrow());
                    assert_eq!(core.deadline_revision_cutoff(), exit_revision);
                    time::timeout(Duration::from_secs(2), driver.flush_peer(peer_id))
                        .await
                        .unwrap()
                        .unwrap();
                    let expected_frame = match &expected {
                        ExitReply::Exit {
                            ..
                        } => {
                            let mut payload = 7_i32
                                .to_ne_bytes()
                                .to_vec();
                            payload.extend_from_slice(b"reason-\xff\0");
                            (u32::from(MessageType::MSG_EXIT), payload)
                        }
                        ExitReply::Detach {
                            ..
                        } => (u32::from(MessageType::MSG_DETACHKILL), b"session-\xfe\0".to_vec()),
                        ExitReply::Shutdown => (u32::from(MessageType::MSG_SHUTDOWN), Vec::new()),
                    };
                    assert_eq!(read_exit_frame(&mut peer), expected_frame, "exit kind {expected:?}");
                    assert_eq!(
                        Read::read(&mut peer, &mut [0])
                            .unwrap_err()
                            .kind(),
                        ErrorKind::WouldBlock
                    );
                    assert!(
                        prompt
                            .upgrade()
                            .is_some()
                    );

                    client_loss::server_client_lost(core.server_borrow(), key);

                    let released = match expected {
                        ExitReply::Exit {
                            status,
                            ..
                        } => ExitReply::Exit {
                            status,
                            message: None,
                        },
                        ExitReply::Detach {
                            mode,
                            ..
                        } => ExitReply::Detach {
                            mode,
                            session: BString::default(),
                        },
                        ExitReply::Shutdown => ExitReply::Shutdown,
                    };
                    view.read(|client| assert_eq!(client.exit_reply(), &released));
                    assert!(
                        prompt
                            .upgrade()
                            .is_none()
                    );
                    let mut budget = 64;
                    driver.dispatch_file_work(&mut budget);
                    assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(0));
                    let mut cutoff = core.deferred_free_turn_cutoff(64);
                    assert_eq!(core.pop_deferred_free(&mut cutoff), Some(DeferredFree::Client(key)));
                    client_lifecycle::free_deferred(core.server_borrow(), key);
                }
                driver.shutdown();
            })
            .unwrap();
        }
    }

    /// Losing a job client during synchronous formatting keeps storage until the driver's safe point.
    #[test]
    fn format_tree_does_not_change_lost_client_deferred_reclamation() {
        use nix::sys::signal;
        use soma_format::format_tree::{FormatFlags, FormatTree};
        use soma_format::jobs::cache_identity::FormatTag;
        use soma_runtime::runtime_startup;
        use soma_tmux_ipc::message_type;

        use crate::core::test_support;
        use crate::test_fixtures as command_test_support;
        use crate::test_fixtures::connect_client;

        let runtime = runtime_startup::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = test_support::test_core();
        let core = owner.shared_state();
        command_test_support::initialize_options(core.mux_borrow());
        let mut driver = RoleDriver::start(owner).unwrap();
        driver.install_process(
            Process::start(b"", b"format-client-loss", signal::SigSet::empty(), message_type::PROTOCOL_VERSION),
            |_, _, _| {},
        );
        let clients = core.client_borrow();
        let baseline_clients = clients.with_clients(|clients| {
            clients
                .clients()
                .count()
        });
        #[cfg(soma_internal_resource_probe)]
        let mut no_tree_census = None;

        for with_tree in [false, true] {
            let (socket, _remote) = StdUnixStream::pair().unwrap();
            let key = connect_client(&core, &mut driver, socket.into());
            let mut tree = with_tree.then(|| {
                FormatTree::new_no_jobs(
                    core.format_borrow(),
                    Some(key),
                    None,
                    FormatTag::None,
                    FormatFlags::NO_JOBS,
                )
            });
            server_client_lost(core.server_borrow(), key);
            server_client_lost(core.server_borrow(), key);
            assert!(clients.with_clients(|clients| {
                clients
                    .active_client(key)
                    .is_none()
            }));
            assert!(
                clients.with_clients(|clients| clients
                    .client(key)
                    .is_some()),
                "storage reclaimed inside lost"
            );
            assert_eq!(
                clients.with_clients(|clients| clients
                    .clients()
                    .count()),
                baseline_clients + 1
            );
            if let Some(tree) = &mut tree {
                assert_eq!(tree.expand(b"still-live"), b"still-live");
            }
            drop(tree);
            driver.retire_peers();
            assert!(
                clients.with_clients(|clients| clients
                    .client(key)
                    .is_some()),
                "storage reclaimed before the boundary"
            );
            assert_eq!(core.deferred_free_turn_cutoff(2), 1, "client must be queued exactly once");

            driver.dispatch_deferred_frees();

            assert!(clients.with_clients(|clients| {
                clients
                    .client(key)
                    .is_none()
            }));
            assert_eq!(
                clients.with_clients(|clients| clients
                    .clients()
                    .count()),
                baseline_clients
            );
            assert_eq!(driver.dispatch_deferred_free_turn(|_, _| panic!("client reclaimed twice")), 0);
            #[cfg(soma_internal_resource_probe)]
            {
                use crate::phases::PEER;

                // Reclamation cancels the peer's tasks; their futures are dropped when the scheduler next runs them.
                driver
                    .scheduler
                    .begin_turn();
                driver.drain_phase(PEER);
                let census = driver
                    .io
                    .resource_snapshot();
                assert_eq!(census.faults, 0);
                if with_tree {
                    assert_eq!(Some(census), no_tree_census, "tree changed the post-reclamation census");
                } else {
                    no_tree_census = Some(census);
                }
            }
        }
    }

    /// Fused peers serviced by a real role driver: dispatch order, the end of a
    /// peer, a dispatch that removes its own peer, a killed peer and shutdown. The
    /// driver installs role signal handlers, so this runs in an isolated child.
    mod fused_peers {
        use std::io::{self, Read, Write};
        use std::os::unix::net::UnixStream as StdUnixStream;
        use std::process as std_process;
        use std::rc::Rc;
        use std::time::Duration;

        use bstr::BString;
        use nix::sys::signal::SigSet;
        use rustix::process;
        use soma_client::client::Client;
        use soma_client::client_flags::ClientFlags;
        use soma_client::client_view::ClientView;
        use soma_id::model_key::ClientKey;
        use soma_proc::process::Process;
        #[cfg(soma_internal_resource_probe)]
        use soma_resource_probe::witness::ledger::live_counts;
        use soma_server::client_lifecycle::create as create_client;
        use soma_server::client_loss;
        use soma_test_harness::child_test::run_isolated_child;
        use soma_tmux_ipc::frame::WIRE_HEADER_LEN;
        use soma_tmux_ipc::message;
        use soma_tmux_ipc::message_type::{MessageType, PROTOCOL_VERSION};
        use soma_tmux_transport::accepted_connection::AcceptedConnection;
        use soma_tmux_transport::peers::{PeerId, Peers};
        use tokio::time::timeout;

        use crate::core::CoreState;
        use crate::driver;
        use crate::driver::{RoleDriver, run_role};
        use crate::phases::PEER;

        const CHILD_ENV: &str = "SOMA_FUSED_PEER_CHILD";
        const CHILD_TEST: &str = "driver::tests::fused_peers::fused_peer_child";

        /// Every role installs a signal callback; these turns deliver no signals.
        fn ignore_signal(_: &CoreState, _: i32, _: &mut driver::IoState) {}

        /// Given a local socket, when accepted, then its immutable credentials match the sender.
        fn credentials_are_captured_at_accept(driver: &mut RoleDriver) {
            // Given
            let (stream, _other) = StdUnixStream::pair().expect("credential socket pair");
            stream
                .set_nonblocking(/* nonblocking */ true)
                .expect("nonblocking credential socket");

            // When
            let peer = driver
                .peers_mut()
                .add_peer(AcceptedConnection::new(stream))
                .expect("accepted peer");

            // Then
            assert_eq!(
                driver
                    .peers_mut()
                    .peer(peer.id())
                    .expect("accepted peer")
                    .credential_ids(),
                (process::getuid().as_raw(), process::getgid().as_raw())
            );

            driver
                .peers_mut()
                .remove_peer(peer.id());
            driver.retire_peers();
        }

        fn wire(message_type: u32, process_id: u32, payload: &[u8]) -> Vec<u8> {
            let length = (WIRE_HEADER_LEN + payload.len()) as u32;
            [message_type, length, PROTOCOL_VERSION, process_id]
                .iter()
                .flat_map(|word| word.to_ne_bytes())
                .chain(
                    payload
                        .iter()
                        .copied(),
                )
                .collect()
        }

        /// The frame this process sends; tests tell frames apart by type and payload only, not by their meaning.
        fn sent(message_type: MessageType, payload: &[u8]) -> Vec<u8> {
            wire(u32::from(message_type), std_process::id(), payload)
        }

        /// A production server client retained so its state remains observable after peer loss.
        fn add_peer(core: &CoreState, driver: &mut RoleDriver) -> (PeerId, ClientKey, StdUnixStream) {
            let (stream, other) = StdUnixStream::pair().expect("failed to create a socket pair");
            stream
                .set_nonblocking(/* nonblocking */ true)
                .expect("failed to make the peer stream nonblocking");

            #[cfg(soma_internal_resource_probe)]
            let descriptors = live_counts().descriptors;

            let key = create_client(core.server_borrow(), AcceptedConnection::new(stream), driver.peers_mut());
            let client = ClientView::new(core.client_borrow(), key);
            client.retain();
            let peer_id = client
                .read(Client::peer_id)
                .expect("new client has no peer");

            // The client holds a clone of the registered peer's capability; frames go out through that peer.
            driver
                .peers_mut()
                .peer(peer_id)
                .expect("new client's peer is not registered");
            #[cfg(soma_internal_resource_probe)]
            assert_eq!(live_counts().descriptors, descriptors + 1, "the peer owns its descriptor");

            other
                .set_read_timeout(Some(Duration::from_secs(5)))
                .expect("failed to bound reads of the other end");

            (peer_id, key, other)
        }

        /// Run role turns until `done`, failing if the role stops making progress.
        async fn turn_until(
            driver: &mut RoleDriver,
            mut done: impl FnMut(&mut RoleDriver) -> bool,
        ) -> io::Result<()> {
            for _ in 0..32 {
                if done(driver) {
                    return Ok(());
                }
                timeout(Duration::from_secs(2), driver.process_turn())
                    .await
                    .expect("the role made no progress")?;
            }
            panic!("the peer did not get there within bounded turns");
        }

        /// The peer left the table; every turn retires removed peers, closing their sockets, before it returns.
        fn closed(driver: &mut RoleDriver, peer: PeerId) -> bool {
            driver
                .peers_mut()
                .peer(peer)
                .is_none()
        }

        /// Remove `peer` as its owner does outside a dispatch; the next safe point closes its socket.
        async fn remove(driver: &mut RoleDriver, peer_id: PeerId) -> io::Result<()> {
            driver
                .peers_mut()
                .remove_peer(peer_id);
            assert!(closed(driver, peer_id));
            driver.retire_peers();
            Ok(())
        }

        /// Given queued identify frames, when serviced, then every capability arrives in wire order before EOF.
        async fn data_is_dispatched_before_the_end_of_the_peer(
            core: &CoreState,
            driver: &mut RoleDriver,
        ) -> io::Result<()> {
            // Given
            let (peer, key, mut other) = add_peer(core, driver);
            let client = ClientView::new(core.client_borrow(), key);
            other.write_all(
                &[
                    wire(u32::from(MessageType::MSG_IDENTIFY_TERMINFO), 0, b"first\0"),
                    wire(u32::from(MessageType::MSG_IDENTIFY_TERMINFO), 0, b"second\0"),
                ]
                .concat(),
            )?;

            // When / Then
            turn_until(driver, |_| {
                client.read(|client| {
                    client
                        .term_caps()
                        .len()
                        == 2
                })
            })
            .await?;
            client.read(|client| {
                assert_eq!(client.term_caps(), [BString::from("first"), BString::from("second")]);
                assert!(
                    !client
                        .flags()
                        .contains(ClientFlags::DEAD),
                    "data dispatch ended the client"
                );
            });
            other.write_all(&wire(u32::from(MessageType::MSG_IDENTIFY_CLIENTPID), 0, &317_i32.to_ne_bytes()))?;
            drop(other);

            turn_until(driver, |driver| closed(driver, peer)).await?;
            client.read(|client| {
                assert_eq!(client.pid(), 317, "EOF overtook a buffered identify frame");
                assert!(
                    client
                        .flags()
                        .contains(ClientFlags::DEAD),
                    "EOF did not notify the client"
                );
                assert!(
                    client
                        .peer_id()
                        .is_none(),
                    "the ended client kept its peer"
                );
            });
            assert!(
                client
                    .send_ready()
                    .is_err(),
                "an ended peer took output"
            );
            assert!(
                driver
                    .peers_mut()
                    .peer(peer)
                    .is_none(),
                "the lost client's peer was not removed"
            );
            client.release();
            Ok(())
        }

        /// Given an invalid frame before valid ones, when dispatch kills its peer, then later frames stay unread.
        async fn an_invalid_message_stops_its_peers_read(
            core: &CoreState,
            driver: &mut RoleDriver,
        ) -> io::Result<()> {
            // Given
            let (peer, key, mut other) = add_peer(core, driver);
            let client = ClientView::new(core.client_borrow(), key);
            other.write_all(
                &[
                    wire(u32::from(MessageType::MSG_IDENTIFY_CLIENTPID), 0, b""),
                    wire(u32::from(MessageType::MSG_IDENTIFY_CLIENTPID), 0, &111_i32.to_ne_bytes()),
                    wire(u32::from(MessageType::MSG_IDENTIFY_CLIENTPID), 0, &222_i32.to_ne_bytes()),
                ]
                .concat(),
            )?;

            // When / Then
            turn_until(driver, |driver| closed(driver, peer)).await?;
            client.read(|client| {
                assert_eq!(client.pid(), 0, "dispatch continued after the invalid frame");
                assert!(
                    client
                        .flags()
                        .contains(ClientFlags::DEAD),
                    "the killed peer did not end its client"
                );
                assert!(
                    client
                        .peer_id()
                        .is_none(),
                    "the lost client kept its peer"
                );
            });
            assert_eq!(other.read(&mut [0; 1])?, 0, "the removed peer's socket stayed open");
            client.release();
            Ok(())
        }

        /// Upstream stops reading a bad peer and ends it once its queue drains.
        async fn a_killed_peer_ends_once_its_output_drains(
            core: &CoreState,
            driver: &mut RoleDriver,
        ) -> io::Result<()> {
            let (peer, key, mut other) = add_peer(core, driver);
            let client = ClientView::new(core.client_borrow(), key);
            let reply = message::lifecycle::Lock {
                command: b"bye",
            }
            .encode();
            client
                .send(&reply)
                .unwrap();
            driver
                .peers_mut()
                .kill_peer(peer);
            assert!(
                client
                    .send(&reply)
                    .is_err(),
                "a bad peer took output"
            );
            other.write_all(&wire(u32::from(MessageType::MSG_IDENTIFY_CLIENTPID), 0, &111_i32.to_ne_bytes()))?;

            turn_until(driver, |driver| closed(driver, peer)).await?;
            client.read(|client| {
                assert_eq!(client.pid(), 0, "a killed peer dispatched input");
                assert!(
                    client
                        .flags()
                        .contains(ClientFlags::DEAD),
                    "the drained peer did not end its client"
                );
            });
            let mut received = vec![
                0;
                WIRE_HEADER_LEN
                    + reply
                        .payload()
                        .len()
            ];
            other.read_exact(&mut received)?;
            assert_eq!(received, sent(MessageType::MSG_LOCK, b"bye\0"));
            // Closing with unread input may reset the socket after its queued output was delivered.
            match other.read(&mut [0; 1]) {
                Ok(0) => {}
                Err(error) if error.kind() == io::ErrorKind::ConnectionReset => {}
                result => panic!("the drained peer's socket did not close: {result:?}"),
            }
            client.release();
            Ok(())
        }

        /// Shutdown writes everything queued, then half-closes: the other side
        /// reads every frame and then the end of the stream. The peer is cancelled,
        /// not ended, so its owner is never told, and nothing it sends is read.
        async fn shutdown_flushes_half_closes_and_reports_no_end(
            core: &CoreState,
            driver: &mut RoleDriver,
        ) -> io::Result<()> {
            let (peer, key, mut other) = add_peer(core, driver);
            let client = ClientView::new(core.client_borrow(), key);
            for payload in [&b"one"[..], b"two"] {
                client
                    .send(
                        &message::lifecycle::Lock {
                            command: payload,
                        }
                        .encode(),
                    )
                    .unwrap();
            }
            timeout(Duration::from_secs(5), driver.shutdown_peers())
                .await
                .expect("shutdown did not finish")?;

            let mut received = Vec::new();
            other.read_to_end(&mut received)?;
            assert_eq!(
                received,
                [sent(MessageType::MSG_LOCK, b"one\0"), sent(MessageType::MSG_LOCK, b"two\0")].concat()
            );

            other.write_all(&wire(u32::from(MessageType::MSG_IDENTIFY_CLIENTPID), 0, &111_i32.to_ne_bytes()))?;
            for _ in 0..4 {
                match timeout(Duration::from_millis(50), driver.process_turn()).await {
                    Ok(turn) => turn?,
                    Err(_) => break,
                }
            }
            client.read(|client| {
                assert_eq!(client.pid(), 0, "a cancelled peer dispatched input");
                assert!(
                    !client
                        .flags()
                        .contains(ClientFlags::DEAD),
                    "shutdown reported peer end"
                );
                assert_eq!(client.peer_id(), Some(peer), "shutdown detached the client's peer");
            });
            remove(driver, peer).await?;
            client_loss::server_client_lost(core.server_borrow(), key);
            client.release();
            Ok(())
        }

        #[test]
        fn fused_peers_dispatch_end_and_shut_down_in_a_fresh_sandbox() {
            run_isolated_child(CHILD_ENV, CHILD_TEST);
        }

        #[test]
        fn fused_peer_child() -> io::Result<()> {
            use std::env;

            use soma_config::options;

            use crate::core::test_support;
            if env::var_os(CHILD_ENV).is_none() {
                return Ok(());
            }

            run_role(|| async {
                let owner = test_support::test_core();
                let core = owner.shared_state();
                let definition = options::option_def::OptionDef::find(b"extended-keys").unwrap();
                let globals = core
                    .mux_borrow()
                    .globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_default(definition, None);
                let mut driver = RoleDriver::start(owner)?;
                #[cfg(soma_internal_resource_probe)]
                let baseline = live_counts();
                credentials_are_captured_at_accept(&mut driver);
                driver.install_process(
                    Process::start(b"", b"fused-peer-test", SigSet::empty(), PROTOCOL_VERSION),
                    ignore_signal,
                );
                eprintln!("TRACE fused peer: ordered identify frames and EOF");
                data_is_dispatched_before_the_end_of_the_peer(&core, &mut driver).await?;
                driver.dispatch_deferred_frees();
                eprintln!("TRACE fused peer: invalid message stops the read");
                an_invalid_message_stops_its_peers_read(&core, &mut driver).await?;
                driver.dispatch_deferred_frees();
                eprintln!("TRACE fused peer: killed peer drains output");
                a_killed_peer_ends_once_its_output_drains(&core, &mut driver).await?;
                driver.dispatch_deferred_frees();
                eprintln!("TRACE fused peer: shutdown half-closes without dispatch");
                shutdown_flushes_half_closes_and_reports_no_end(&core, &mut driver).await?;
                driver.dispatch_deferred_frees();
                *driver.peers_mut() = Peers::new(
                    Rc::clone(
                        core.mux_borrow()
                            .streams()
                            .io(),
                    ),
                    core.spawner()
                        .clone(),
                    PEER,
                );
                #[cfg(soma_internal_resource_probe)]
                {
                    let counts = live_counts();
                    assert_eq!(
                        [counts.descriptors, counts.registrations],
                        [baseline.descriptors, baseline.registrations],
                        "a fused peer kept a descriptor or registration"
                    );
                }
                driver.shutdown();
                Ok(())
            })?
        }
    }

    mod peer_contracts {
        use std::future::Future;
        use std::io::{ErrorKind, IoSlice, Read, Write};
        use std::mem::MaybeUninit;
        use std::os::fd::{AsFd, OwnedFd};
        use std::os::unix::net::UnixStream as StdUnixStream;
        use std::sync::Arc;
        use std::time::Duration;
        use std::{env, process};

        use nix::sys::signal;
        use nix::sys::signal::{Signal as NixSignal, raise};
        use rustix::net::{SendAncillaryBuffer, SendAncillaryMessage, SendFlags, sendmsg};
        use rustix::process::Signal;
        use rustix::{io as rustix_io, net};
        use soma_client::client::Client;
        use soma_client::client_flags::ClientFlags;
        use soma_client::client_messages::ClientIdentify;
        use soma_client::client_view::{ClientSendFailed, ClientView};
        use soma_command::queue::cmd_ctx::CmdCtx;
        use soma_command::queue::executor::{CmdResult, Executor};
        use soma_config::options;
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;
        use soma_id::model_key::ClientKey;
        use soma_interaction::continuations;
        use soma_interaction::prompt::dispatch;
        use soma_language::command::Command;
        use soma_language::command_id::CommandId;
        use soma_proc::process::Process;
        use soma_resource_probe::witness::descriptor::Descriptor;
        use soma_server::client_lifecycle::create as create_client;
        use soma_server::client_loss::server_client_lost;
        use soma_server::event_dispatch;
        use soma_server::event_dispatch::SinkExecutor;
        use soma_server::server_borrow::ServerBorrow;
        use soma_test_harness::child_test::run_isolated_child;
        use soma_tmux_ipc::frame::{IMSG_FD_MARK, WIRE_HEADER_LEN};
        use soma_tmux_ipc::message::identify::IdentifyDone;
        use soma_tmux_ipc::message::lifecycle::Lock;
        use soma_tmux_ipc::message_type::{MessageType, PROTOCOL_VERSION};
        use soma_tmux_ipc::outgoing::Outgoing;
        use soma_tmux_transport::accepted_connection::AcceptedConnection;
        use soma_tmux_transport::peer_session::PeerEvent;
        use soma_tmux_transport::peers::PeerId;
        use tokio::task;
        use tokio::time::timeout;

        use crate::core::{CoreState, test_support as core_test_support};
        use crate::core_owner::CoreOwner;
        use crate::driver::tests::{record_trace, trace};
        use crate::driver::{IoState, RoleDriver, run_role, service_peer};
        use crate::phases::PEER;
        use crate::test_fixtures;

        /// These scenes dispatch peer frames without executing a command queue.
        fn unexpected_command(id: CommandId, _: &Command, _: &mut CmdCtx<'_, '_>) -> CmdResult {
            panic!("the peer test table binds no handler for {id:?}")
        }

        /// Real server-side client and peer; only the remote socket belongs to the fixture.
        struct ConnectedClient<'a> {
            driver: &'a mut RoleDriver,
            core: Arc<CoreState>,
            peer: PeerId,
            client: ClientKey,
            remote: StdUnixStream,
        }

        /// Whether the server end of the peer socket is open, seen from `remote`: a one-byte write succeeds while
        /// it is open and fails with `EPIPE` once it is closed. Only for peers that read no more frames, since the
        /// probe byte stays in the server's receive buffer.
        fn server_end_open(remote: &StdUnixStream) -> bool {
            match net::send(remote, b"\0", SendFlags::NOSIGNAL) {
                Ok(_) => true,
                Err(rustix_io::Errno::PIPE) => false,
                Err(error) => panic!("unexpected peer socket probe error: {error}"),
            }
        }

        impl<'a> ConnectedClient<'a> {
            async fn new(driver: &'a mut RoleDriver) -> Self {
                let core = driver
                    .io
                    .core
                    .shared_state();

                driver.install_process(
                    Process::start(b"", b"peer-contract", signal::SigSet::empty(), PROTOCOL_VERSION),
                    |_, _, _| {},
                );

                let (stream, remote) = StdUnixStream::pair().unwrap();
                remote
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                stream
                    .set_nonblocking(/* nonblocking */ true)
                    .unwrap();

                let client =
                    create_client(core.server_borrow(), AcceptedConnection::new(stream), driver.peers_mut());

                // One reactor turn reports the newly registered socket writable, so a requested turn that
                // bypasses waiting can still write.
                task::yield_now().await;

                let view = ClientView::new(core.client_borrow(), client);
                view.retain();
                let peer = view
                    .read(Client::peer_id)
                    .unwrap();

                Self {
                    driver,
                    core,
                    peer,
                    client,
                    remote,
                }
            }

            /// Queues a server-to-client frame through the client's own send path.
            fn queue_frame(&self, message: &Outgoing) -> Result<(), ClientSendFailed> {
                ClientView::new(
                    self.core
                        .client_borrow(),
                    self.client,
                )
                .send(message)
            }

            /// Sends `bytes` from the client end, `descriptor` travelling with their first byte.
            fn send(&mut self, bytes: &[u8], descriptor: Option<OwnedFd>) {
                if let Some(descriptor) = descriptor {
                    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
                    let mut ancillary = SendAncillaryBuffer::new(&mut space);
                    let descriptors = [descriptor.as_fd()];
                    assert!(ancillary.push(SendAncillaryMessage::ScmRights(&descriptors)));
                    assert_eq!(
                        sendmsg(&self.remote, &[IoSlice::new(bytes)], &mut ancillary, SendFlags::empty())
                            .unwrap(),
                        bytes.len()
                    );
                } else {
                    self.remote
                        .write_all(bytes)
                        .unwrap();
                }
            }

            /// One turn's peer phase alone: staged frames join the write queue, then socket I/O loops and sessions run.
            async fn peer_phase(&mut self) {
                self.driver
                    .peers_mut()
                    .drain_outbox();
                timeout(
                    Duration::from_secs(2),
                    self.driver
                        .wait_for_progress(),
                )
                .await
                .unwrap()
                .unwrap();
                self.driver
                    .scheduler
                    .begin_turn();
                self.driver
                    .drain_phase(PEER);
            }

            /// Runs peer phases until this peer's session reports, then services the report as the role does.
            async fn service(&mut self) {
                loop {
                    if let Some((id, event)) = self
                        .driver
                        .peers_mut()
                        .pop_ready()
                    {
                        assert_eq!(id, self.peer, "another peer reported");
                        service_peer(id, event, self.driver);
                        return;
                    }
                    self.peer_phase()
                        .await;
                }
            }

            /// Uses the existing synchronous event subscriber boundary instead of removed file callbacks.
            fn observe_resizes(&self) {
                let name = format!("peer-observer-{:?}", self.client);
                let session = test_fixtures::clients::session(&self.core, name.as_bytes());
                test_fixtures::link_window(&self.core, session, 0, b"peer-observer");
                self.core
                    .client_borrow()
                    .with_registry_and_clients_mut(|models, clients| {
                        clients
                            .client_mut(self.client)
                            .unwrap()
                            .set_session(Some(
                                models
                                    .session(session)
                                    .unwrap(),
                            ));
                    });
            }

            fn assert_live(&self) {
                let view = ClientView::new(
                    self.core
                        .client_borrow(),
                    self.client,
                );
                assert!(
                    !view
                        .read(Client::flags)
                        .contains(ClientFlags::DEAD)
                );
                assert_eq!(view.read(Client::peer_id), Some(self.peer));
            }

            /// Peer removal makes another terminal delivery impossible, not merely harmless to a dead owner.
            fn assert_ended_once(&mut self) {
                let clients = self
                    .core
                    .client_borrow();
                let view = ClientView::new(clients, self.client);
                assert!(
                    view.read(Client::flags)
                        .contains(ClientFlags::DEAD)
                );
                assert_eq!(view.read(Client::peer_id), None);
                assert!(
                    self.driver
                        .peers_mut()
                        .peer(self.peer)
                        .is_none()
                );
                let pins = clients.with_clients(|clients| clients.client_pins(self.client));
                for event in [PeerEvent::Readable, PeerEvent::Ended] {
                    service_peer(self.peer, event, self.driver);
                    assert_eq!(clients.with_clients(|clients| clients.client_pins(self.client)), pins);
                    assert!(
                        self.driver
                            .peers_mut()
                            .peer(self.peer)
                            .is_none()
                    );
                }
                assert!(
                    self.queue_frame(&IdentifyDone.encode())
                        .is_err()
                );
            }

            async fn finish(self) {
                let view = ClientView::new(
                    self.core
                        .client_borrow(),
                    self.client,
                );
                if !view
                    .read(Client::flags)
                    .contains(ClientFlags::DEAD)
                {
                    server_client_lost(
                        self.core
                            .server_borrow(),
                        self.client,
                    );
                }
                self.driver
                    .retire_peers();
                assert!(!server_end_open(&self.remote), "retirement left the peer socket open");
                view.release();
                self.driver
                    .dispatch_deferred_frees();
            }
        }

        fn start_driver() -> RoleDriver {
            start_driver_with_owner(core_test_support::test_core())
        }

        fn start_driver_with_sinks(sinks: &'static SinkExecutor) -> RoleDriver {
            static EXECUTOR: Executor =
                Executor::new(unexpected_command, continuations::dispatch, dispatch::deliver);
            let owner = core_test_support::tables_core(&EXECUTOR, sinks);
            test_fixtures::initialize_options(owner.mux_borrow());
            Events::new(
                owner
                    .server_borrow()
                    .events()
                    .dispatch(),
            )
            .add_sink(b"client-resized", SinkKind::HookEvent);
            start_driver_with_owner(owner)
        }

        fn start_driver_with_owner(owner: CoreOwner) -> RoleDriver {
            let definition = options::option_def::OptionDef::find(b"extended-keys").unwrap();
            let globals = owner
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(definition, None);
            RoleDriver::start(owner).unwrap()
        }

        /// A real role signal commits an owner-visible marker before peer delivery.
        fn mark_signal(core: &CoreState, signum: i32, _io: &mut IoState) {
            assert_eq!(signum, Signal::USR1.as_raw());
            let key = core
                .client_borrow()
                .with_clients(|clients| clients.client_keys()[0]);
            ClientView::new(core.client_borrow(), key).update(|client| {
                client.apply_flags(ClientFlags::READ_ONLY, ClientFlags::empty());
            });
        }

        fn frame(kind: MessageType, version: u32, payload: &[u8], descriptor: bool) -> Vec<u8> {
            let length = (WIRE_HEADER_LEN + payload.len()) as u32 | if descriptor { IMSG_FD_MARK } else { 0 };
            [u32::from(kind), length, version, 0]
                .into_iter()
                .flat_map(u32::to_ne_bytes)
                .chain(
                    payload
                        .iter()
                        .copied(),
                )
                .collect()
        }

        fn resize_frame() -> Vec<u8> {
            frame(MessageType::MSG_RESIZE, PROTOCOL_VERSION, &[], /* descriptor */ false)
        }

        fn sent(kind: MessageType, payload: &[u8]) -> Vec<u8> {
            let mut bytes = frame(kind, PROTOCOL_VERSION, payload, false);
            bytes[12..16].copy_from_slice(&process::id().to_ne_bytes());
            bytes
        }

        fn run_case<F: Future<Output = ()>>(name: &str, check: impl FnOnce() -> F) {
            const ENV: &str = "SOMA_DRIVER_PEER_CONTRACT_CHILD";
            if env::var_os(ENV).is_none() {
                run_isolated_child(ENV, &format!("driver::tests::peer_contracts::{name}"));
                return;
            }
            eprintln!("TRACE peer contract: {name}");
            run_role(check).unwrap();
        }

        #[test]
        fn each_frame_commits_and_releases_its_descriptor_before_the_next_frame() {
            fn observe(server: ServerBorrow<'_>, _: &Notification) {
                let clients = server.clients();
                let client = clients.with_clients(|clients| clients.client_keys()[0]);
                let view = ClientView::new(clients, client);
                // The identified stdout owns the witness socket, so the plain callback can observe actual EOF.
                let descriptor = view
                    .update(|client| {
                        client
                            .identified()
                            .take_stdout()
                    })
                    .unwrap();
                let mut probe = StdUnixStream::from(descriptor.release_ownership());
                match trace(server).len() {
                    0 => {
                        let options = server
                            .mux()
                            .globals()
                            .global_options();
                        let keep = options
                            .borrow()
                            .get_only(b"@keep")
                            .unwrap()
                            .required_string(b"@keep")
                            == b"yes";
                        if keep {
                            let kept = view
                                .update(|client| {
                                    client
                                        .identified()
                                        .take_stdin()
                                })
                                .expect("identify did not commit its FD");
                            let mut kept = StdUnixStream::from(kept.release_ownership());
                            kept.write_all(b"owned")
                                .unwrap();
                            let mut received = [0; 5];
                            probe
                                .read_exact(&mut received)
                                .unwrap();
                            assert_eq!(&received, b"owned");
                        } else {
                            assert_eq!(view.read(|client| client.pid()), 317, "previous frame did not commit");
                            assert_eq!(
                                probe
                                    .read(&mut [0])
                                    .unwrap(),
                                0,
                                "previous message still owns its FD"
                            );
                        }
                    }
                    1 => {
                        assert_eq!(
                            probe
                                .read(&mut [0])
                                .unwrap(),
                            0,
                            "consumer did not release its FD"
                        );
                    }
                    _ => panic!("unexpected extra resize delivery"),
                }
                ClientIdentify::new(clients, client).stdout(Some(Descriptor::owned(probe.into())));
                record_trace(server, b"x");
            }
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                observe,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            run_case("each_frame_commits_and_releases_its_descriptor_before_the_next_frame", || async {
                let mut driver = start_driver_with_sinks(&SINKS);
                for keep in [false, true] {
                    let mut fixture = ConnectedClient::new(&mut driver).await;
                    let (descriptor, probe) = StdUnixStream::pair().unwrap();
                    probe
                        .set_read_timeout(Some(Duration::from_secs(2)))
                        .unwrap();
                    let options = fixture
                        .core
                        .mux_borrow()
                        .globals()
                        .global_options();
                    options
                        .borrow_mut()
                        .set_string(b"@trace", b"", false);
                    options
                        .borrow_mut()
                        .set_string(b"@keep", if keep { b"yes".as_slice() } else { b"no" }, false);
                    ClientIdentify::new(
                        fixture
                            .core
                            .client_borrow(),
                        fixture.client,
                    )
                    .stdout(Some(Descriptor::owned(probe.into())));
                    fixture.observe_resizes();
                    let first = if keep {
                        frame(MessageType::MSG_IDENTIFY_STDIN, PROTOCOL_VERSION, &[], true)
                    } else {
                        frame(
                            MessageType::MSG_IDENTIFY_CLIENTPID,
                            PROTOCOL_VERSION,
                            &317_i32.to_ne_bytes(),
                            true,
                        )
                    };
                    fixture.send(&[first, resize_frame(), resize_frame()].concat(), Some(descriptor.into()));
                    fixture
                        .service()
                        .await;
                    assert_eq!(
                        trace(
                            fixture
                                .core
                                .server_borrow()
                        ),
                        b"xx",
                        "one read did not synchronously dispatch every frame"
                    );
                    assert!(
                        fixture
                            .driver
                            .peers_mut()
                            .next_frame(fixture.peer)
                            .unwrap()
                            .is_none()
                    );
                    fixture.assert_live();
                    fixture
                        .finish()
                        .await;
                }
                driver.shutdown();
            });
        }

        #[test]
        fn version_rejection_closes_the_frame_fd_then_drains_before_none() {
            run_case("version_rejection_closes_the_frame_fd_then_drains_before_none", || async {
                let mut driver = start_driver();
                let mut fixture = ConnectedClient::new(&mut driver).await;
                let (descriptor, mut probe) = StdUnixStream::pair().unwrap();
                probe
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let bytes = [
                    frame(
                        MessageType::MSG_IDENTIFY_CLIENTPID,
                        PROTOCOL_VERSION - 1,
                        &317_i32.to_ne_bytes(),
                        true,
                    ),
                    frame(MessageType::MSG_IDENTIFY_CLIENTPID, PROTOCOL_VERSION, &111_i32.to_ne_bytes(), false),
                ]
                .concat();
                fixture.send(&bytes, Some(descriptor.into()));
                for _ in 0..32 {
                    fixture
                        .queue_frame(&IdentifyDone.encode())
                        .unwrap();
                }
                fixture
                    .service()
                    .await;
                let peer = fixture
                    .driver
                    .peers_mut()
                    .peer(fixture.peer)
                    .unwrap();
                assert!(peer.is_bad() && !peer.is_terminal() && peer.has_pending_output());
                fixture.assert_live();
                assert_eq!(
                    ClientView::new(
                        fixture
                            .core
                            .client_borrow(),
                        fixture.client
                    )
                    .read(|client| client.pid()),
                    0
                );
                assert!(
                    fixture
                        .queue_frame(&IdentifyDone.encode())
                        .is_err()
                );
                assert_eq!(
                    probe
                        .read(&mut [0])
                        .unwrap(),
                    0
                );

                fixture
                    .service()
                    .await;
                fixture.assert_ended_once();
                let mut received = vec![0; 33 * WIRE_HEADER_LEN];
                fixture
                    .remote
                    .read_exact(&mut received)
                    .unwrap();
                assert_eq!(
                    received,
                    [
                        vec![sent(MessageType::MSG_IDENTIFY_DONE, &[]); 32].concat(),
                        sent(MessageType::MSG_VERSION, &[])
                    ]
                    .concat()
                );
                fixture
                    .finish()
                    .await;
                driver.shutdown();
            });
        }

        /// Given a peer with nothing waiting to write, when one service dispatches a frame that queues a reply, then
        /// the reply waits for the next service and leaves in one write with what role maintenance queued in between:
        /// upstream writes only when `EV_WRITE` was armed as the loop polled, so a reply and its MSG_EXIT share a send.
        #[test]
        fn a_reply_queued_by_dispatch_leaves_with_the_next_turns_frames() {
            use soma_tmux_ipc::message::lifecycle::Exit;

            fn reply(server: ServerBorrow<'_>, _: &Notification) {
                let clients = server.clients();
                let client = clients.with_clients(|clients| clients.client_keys()[0]);
                assert!(
                    ClientView::new(clients, client)
                        .send(&IdentifyDone.encode())
                        .is_ok()
                );
            }
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                reply,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            run_case("a_reply_queued_by_dispatch_leaves_with_the_next_turns_frames", || async {
                // Given
                let mut driver = start_driver_with_sinks(&SINKS);
                let mut fixture = ConnectedClient::new(&mut driver).await;
                fixture.observe_resizes();
                fixture.send(&resize_frame(), None);
                fixture
                    .remote
                    .set_nonblocking(true)
                    .unwrap();

                // When
                fixture
                    .service()
                    .await;

                // Then
                assert_eq!(
                    fixture
                        .remote
                        .read(&mut [0])
                        .unwrap_err()
                        .kind(),
                    ErrorKind::WouldBlock,
                    "the reply went out in the service that queued it"
                );

                // When
                let exit = Exit {
                    status: 0,
                    message: None,
                }
                .encode();
                fixture
                    .queue_frame(&exit)
                    .unwrap();
                fixture
                    .peer_phase()
                    .await;

                // Then
                fixture
                    .remote
                    .set_nonblocking(false)
                    .unwrap();
                let mut received = vec![
                    0;
                    2 * WIRE_HEADER_LEN
                        + exit
                            .payload()
                            .len()
                ];
                fixture
                    .remote
                    .read_exact(&mut received)
                    .unwrap();
                assert_eq!(
                    received,
                    [sent(MessageType::MSG_IDENTIFY_DONE, &[]), sent(MessageType::MSG_EXIT, exit.payload())]
                        .concat()
                );
                fixture
                    .finish()
                    .await;
                driver.shutdown();
            });
        }

        #[test]
        fn callback_removal_stops_the_same_read_and_retires_after_return() {
            fn remove(server: ServerBorrow<'_>, _: &Notification) {
                let clients = server.clients();
                let client = clients.with_clients(|clients| clients.client_keys()[0]);
                let view = ClientView::new(clients, client);
                let descriptor = view
                    .update(|client| {
                        client
                            .identified()
                            .take_stdout()
                    })
                    .unwrap();
                let mut probe = StdUnixStream::from(descriptor.release_ownership());
                assert!(
                    view.read(Client::flags)
                        .contains(ClientFlags::READ_ONLY),
                    "peer dispatch overtook the signal stage"
                );
                server_client_lost(server, client);
                assert_eq!(view.read(Client::peer_id), None);
                assert!(
                    view.send(&IdentifyDone.encode())
                        .is_err()
                );
                assert_eq!(
                    probe
                        .read(&mut [0])
                        .unwrap_err()
                        .kind(),
                    ErrorKind::WouldBlock,
                    "socket retired inside dispatch"
                );
                record_trace(server, b"x");
            }
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                remove,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            run_case("callback_removal_stops_the_same_read_and_retires_after_return", || async {
                let mut driver = start_driver_with_sinks(&SINKS);
                let mut fixture = ConnectedClient::new(&mut driver).await;
                let probe = fixture
                    .remote
                    .try_clone()
                    .unwrap();
                probe
                    .set_nonblocking(true)
                    .unwrap();
                let options = fixture
                    .core
                    .mux_borrow()
                    .globals()
                    .global_options();
                options
                    .borrow_mut()
                    .set_string(b"@trace", b"", false);
                ClientIdentify::new(
                    fixture
                        .core
                        .client_borrow(),
                    fixture.client,
                )
                .stdout(Some(Descriptor::owned(probe.into())));
                fixture.observe_resizes();
                // Poll the new peer's read session before the signal makes the next turn bypass I/O waiting.
                fixture
                    .peer_phase()
                    .await;
                // One real turn delivers the signal, removes the owner, retires, then reaches I/O.
                fixture
                    .driver
                    .io
                    .signal_callback = Some(mark_signal);
                raise(NixSignal::SIGUSR1).unwrap();
                // Collect the delivered count before the requested turn bypasses polling.
                fixture
                    .driver
                    .wait_for_progress()
                    .await
                    .unwrap();
                fixture.send(
                    &[
                        resize_frame(),
                        frame(
                            MessageType::MSG_IDENTIFY_CLIENTPID,
                            PROTOCOL_VERSION,
                            &111_i32.to_ne_bytes(),
                            false,
                        ),
                    ]
                    .concat(),
                    None,
                );
                // One reactor turn sees the bytes and makes the socket I/O loop runnable.
                task::yield_now().await;
                // The probe clone made the shared socket nonblocking: no EOF yet means the server end is open.
                assert_eq!(
                    fixture
                        .remote
                        .read(&mut [0])
                        .unwrap_err()
                        .kind(),
                    ErrorKind::WouldBlock,
                    "peer socket closed before the turn"
                );
                fixture
                    .driver
                    .io_context()
                    .request_core_turn();
                fixture
                    .driver
                    .process_turn()
                    .await
                    .unwrap();
                assert_eq!(
                    trace(
                        fixture
                            .core
                            .server_borrow()
                    ),
                    b"x"
                );
                assert_eq!(
                    ClientView::new(
                        fixture
                            .core
                            .client_borrow(),
                        fixture.client
                    )
                    .read(|client| client.pid()),
                    0,
                    "read continued after callback removed its owner"
                );
                fixture.assert_ended_once();
                // Reading EOF from the remote end shows the retired peer's socket is closed.
                fixture
                    .remote
                    .set_nonblocking(false)
                    .unwrap();
                assert_eq!(
                    fixture
                        .remote
                        .read(&mut [0])
                        .unwrap(),
                    0
                );
                fixture
                    .finish()
                    .await;
                driver.shutdown();
            });
        }

        #[test]
        fn flush_shutdown_and_turn_errors_keep_their_distinct_contracts() {
            run_case("flush_shutdown_and_turn_errors_keep_their_distinct_contracts", || async {
                let mut driver = start_driver();
                let mut fixture = ConnectedClient::new(&mut driver).await;
                fixture
                    .queue_frame(
                        &Lock {
                            command: b"ordinary",
                        }
                        .encode(),
                    )
                    .unwrap();
                fixture
                    .driver
                    .flush_peer(fixture.peer)
                    .await
                    .unwrap();
                let mut ordinary = vec![0; WIRE_HEADER_LEN + b"ordinary\0".len()];
                fixture
                    .remote
                    .read_exact(&mut ordinary)
                    .unwrap();
                assert_eq!(ordinary, sent(MessageType::MSG_LOCK, b"ordinary\0"));
                assert!(
                    !fixture
                        .driver
                        .peers_mut()
                        .peer(fixture.peer)
                        .unwrap()
                        .has_pending_output()
                );
                fixture.assert_live();
                fixture
                    .queue_frame(
                        &Lock {
                            command: b"queued",
                        }
                        .encode(),
                    )
                    .unwrap();
                fixture
                    .driver
                    .process_mut()
                    .request_exit();
                fixture
                    .driver
                    .io_context()
                    .request_core_turn();
                fixture
                    .driver
                    .flush_peer(fixture.peer)
                    .await
                    .unwrap();
                assert!(
                    fixture
                        .driver
                        .io
                        .core
                        .take_core_turn_request(),
                    "exit flush entered a turn"
                );
                assert!(
                    fixture
                        .driver
                        .peers_mut()
                        .peer(fixture.peer)
                        .unwrap()
                        .has_pending_output()
                );
                // Shutdown deliberately ignores process exit and still flushes the pending frame.
                fixture
                    .driver
                    .shutdown_peers()
                    .await
                    .unwrap();
                let mut received = Vec::new();
                fixture
                    .remote
                    .read_to_end(&mut received)
                    .unwrap();
                assert_eq!(received, sent(MessageType::MSG_LOCK, b"queued\0"));
                fixture.assert_live();
                assert!(
                    fixture
                        .driver
                        .peers_mut()
                        .peer(fixture.peer)
                        .unwrap()
                        .is_terminal()
                );
                fixture
                    .driver
                    .peers_mut()
                    .remove_peer(fixture.peer);
                let error = fixture
                    .driver
                    .flush_peer(fixture.peer)
                    .await
                    .unwrap_err();
                assert_eq!(error.kind(), ErrorKind::BrokenPipe);
                assert_eq!(error.to_string(), "peer ended with pending output");
                fixture
                    .finish()
                    .await;

                for shutdown in [false, true] {
                    let fixture = ConnectedClient::new(&mut driver).await;
                    fixture
                        .queue_frame(
                            &Lock {
                                command: b"pending",
                            }
                            .encode(),
                        )
                        .unwrap();
                    fixture
                        .driver
                        .peers_mut()
                        .drain_outbox();
                    fixture
                        .driver
                        .peers_mut()
                        .shutdown_peer(fixture.peer)
                        .unwrap();
                    let error = if shutdown {
                        fixture
                            .driver
                            .shutdown_peers()
                            .await
                            .unwrap_err()
                    } else {
                        fixture
                            .driver
                            .flush_peer(fixture.peer)
                            .await
                            .unwrap_err()
                    };
                    assert_eq!(error.kind(), ErrorKind::BrokenPipe);
                    assert_eq!(error.to_string(), "peer ended with pending output");
                    fixture.assert_live();
                    fixture
                        .finish()
                        .await;
                }

                driver.shutdown();
            });
        }

        /// Upstream `proc_event_cb()` ends a peer its dispatch made bad once its write queue is empty, in the same
        /// callback: the client is lost before `server_loop()` runs its queue (regress `cfg-client-lost-before-wait`).
        #[test]
        fn a_peer_made_bad_with_nothing_queued_ends_in_the_same_service() {
            run_case("a_peer_made_bad_with_nothing_queued_ends_in_the_same_service", || async {
                let mut driver = start_driver();
                let mut fixture = ConnectedClient::new(&mut driver).await;
                // A command frame too short for its argument count is rejected, which kills the peer.
                fixture.send(&frame(MessageType::MSG_COMMAND, PROTOCOL_VERSION, &[], false), None);
                fixture
                    .service()
                    .await;
                fixture.assert_ended_once();
                fixture
                    .finish()
                    .await;
                driver.shutdown();
            });
        }

        #[test]
        fn malformed_read_and_write_errors_notify_once() {
            use std::net::Shutdown;
            run_case("malformed_read_and_write_errors_notify_once", || async {
                let mut driver = start_driver();
                for malformed in [true, false] {
                    let mut fixture = ConnectedClient::new(&mut driver).await;
                    if malformed {
                        let mut bytes = frame(MessageType::MSG_IDENTIFY_DONE, PROTOCOL_VERSION, &[], false);
                        bytes[4..8].copy_from_slice(&1_u32.to_ne_bytes());
                        fixture.send(&bytes, None);
                    } else {
                        fixture
                            .remote
                            .shutdown(Shutdown::Read)
                            .unwrap();
                        fixture
                            .queue_frame(
                                &Lock {
                                    command: b"write-error",
                                }
                                .encode(),
                            )
                            .unwrap();
                    }
                    fixture
                        .service()
                        .await;
                    fixture.assert_ended_once();
                    assert!(server_end_open(&fixture.remote), "retired inside the dispatch");
                    fixture
                        .finish()
                        .await;
                }
                driver.shutdown();
            });
        }
    }

    #[cfg(soma_internal_resource_probe)]
    mod tty_census {
        use soma_id::model_key::ClientPin;
        use soma_mux::deferred_free::DeferredFree;
        use soma_turn::scheduler::Scheduler;

        use super::IoState;
        use crate::core::test_support::test_core;
        use crate::phases::PHASE_COUNT;
        use crate::test_fixtures::clients::register_test_client;

        /// Given no active clients, when a detached client retains input, then its terminal still reports.
        #[test]
        fn empty_and_detached_clients_keep_tty_coverage_complete() {
            // Given
            let state = IoState::new(test_core(), Scheduler::new(PHASE_COUNT).spawner());
            let baseline = state.resource_snapshot();
            // Without an installed process role, only the peer family is deliberately unreported.
            assert!(
                baseline
                    .fields()
                    .contains("coverage=peer faults=0"),
                "{}",
                baseline.fields()
            );
            let input = b"retained-\xff";
            let core = &state.core;
            let clients = core.client_borrow();
            let key = register_test_client(core, b"detached-census");
            clients.with_clients_mut(|clients| {
                let client = clients
                    .client_mut(key)
                    .unwrap();
                client
                    .tty_mut()
                    .feed_input(input);
            });
            let active = state.resource_snapshot();
            assert_eq!(active.payload_bytes - baseline.payload_bytes, input.len());

            // When
            clients.with_clients_mut(|clients| {
                assert!(clients.detach_client(key));
                assert!(
                    clients
                        .client_keys()
                        .is_empty()
                );
            });

            // Then
            assert_eq!(state.resource_snapshot(), active);
            // Release the registration pin through the public owner path, which queues the client's reclamation.
            clients
                .pins()
                .release(ClientPin::new(key));
            let mut cutoff = core.deferred_free_turn_cutoff(64);
            assert_eq!(core.pop_deferred_free(&mut cutoff), Some(DeferredFree::Client(key)));
            let removed = clients.with_clients_mut(|clients| clients.remove_client(key));
            drop(removed.expect("detached unpinned client is removed"));
            assert_eq!(state.resource_snapshot(), baseline);
        }
    }

    #[test]
    fn runtime_creation_error_is_returned_before_role_start() {
        let result = build_role_runtime(|| Err(io::Error::other("injected runtime failure")));
        assert_eq!(
            result
                .expect_err("injected runtime creation unexpectedly succeeded")
                .kind(),
            ErrorKind::Other
        );
    }

    /// Root and driver views share the turn request, and the driver's wait consumes it exactly once.
    #[test]
    fn a_requested_turn_reaches_the_lending_io_state() {
        use crate::core::test_support;
        run_role(|| async {
            let owner = test_support::test_core();
            let root = owner.shared_state();
            let mut driver = RoleDriver::start(owner).unwrap();
            assert!(!root.take_core_turn_request());
            root.server_io()
                .request_core_turn();
            driver
                .wait_for_progress()
                .await
                .unwrap();
            assert!(!root.take_core_turn_request(), "the driver's wait did not consume the request");
            driver
                .io_context()
                .request_core_turn();
            assert!(root.take_core_turn_request(), "the driver's view did not reach the root");
            assert!(!root.take_core_turn_request(), "the request was consumed twice");
            driver.shutdown();
        })
        .unwrap();
    }

    #[test]
    fn an_item_woken_outside_a_turn_makes_wait_for_progress_ready() {
        use std::task::{Context, Waker};

        use soma_command::queue::queues;
        use soma_turn::completion;

        use crate::core::test_support;

        run_role(|| async {
            let owner = test_support::test_core();
            let root = owner.shared_state();
            let mut driver = RoleDriver::start(owner).unwrap();
            let command = root.command_borrow();
            let (send, receive) = completion::completion();
            command
                .command_state()
                .tasks()
                .append(command, None, b"outside-turn", |_, _| {
                    Box::pin(async move {
                        receive
                            .await
                            .unwrap();
                        Ok(())
                    })
                });
            assert_eq!(queues::cmdq_next(command, None, &mut driver.io_context()), 1);
            root.take_core_turn_request();

            // The source wakes only the keyed item; no process turn or scheduler phase runs here.
            {
                let mut waiting = Box::pin(driver.wait_for_progress());
                let mut context = Context::from_waker(Waker::noop());
                assert!(
                    waiting
                        .as_mut()
                        .poll(&mut context)
                        .is_pending()
                );
                assert!(!send.is_abandoned());
                send.complete(());
                assert!(
                    waiting
                        .as_mut()
                        .poll(&mut context)
                        .is_ready()
                );
            }

            assert_eq!(queues::cmdq_next(command, None, &mut driver.io_context()), 1);
            driver.shutdown();
        })
        .unwrap();
    }

    #[test]
    fn released_command_pins_wake_the_driver_and_are_applied_before_reclamation() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::task::{Context, Wake, Waker};

        use soma_command::queue::command_pins::CommandPins;
        use soma_mux::session::sessions::Sessions;

        use crate::core::test_support;
        use crate::test_fixtures::clients;

        /// Counts notifications without polling the driver from a destructor.
        #[derive(Default)]
        struct ReleaseWakeCounter(AtomicUsize);

        impl Wake for ReleaseWakeCounter {
            fn wake(self: Arc<Self>) {
                self.0
                    .fetch_add(1, Ordering::SeqCst);
            }
        }

        run_role(|| async {
            let owner = test_support::test_core();
            let root = owner.shared_state();
            let mut driver = RoleDriver::start(owner).unwrap();
            let client = clients::register_test_client(&root, b"command-release");
            let session = clients::session(&root, b"command-release");
            let command = root.command_borrow();
            let pins = CommandPins::retain(command, Some(client), Some(session), b"command-release");
            Sessions::new(command.mux()).unpin(session, b"fixture-creation");
            root.take_core_turn_request();
            assert!(!driver.has_deferred_frees());
            // The test retains the wake counter while the release queue holds only its waker.
            let wakes = Arc::new(ReleaseWakeCounter::default());
            let waker = Waker::from(Arc::clone(&wakes));
            let mut context = Context::from_waker(&waker);
            {
                let mut waiting = Box::pin(driver.wait_for_progress());
                assert!(
                    waiting
                        .as_mut()
                        .poll(&mut context)
                        .is_pending()
                );
                drop(pins);
                assert_ne!(
                    wakes
                        .0
                        .load(Ordering::SeqCst),
                    0,
                    "releasing command pins did not wake the driver"
                );
                assert_eq!(
                    command
                        .clients()
                        .with_clients(|clients| clients.client_pins(client)),
                    Some(2)
                );
                assert!(
                    waiting
                        .as_mut()
                        .poll(&mut context)
                        .is_ready()
                );
            }
            assert!(!driver.has_deferred_frees(), "a destructor reentered model state");
            driver.dispatch_deferred_frees();
            assert_eq!(
                command
                    .clients()
                    .with_clients(|clients| clients.client_pins(client)),
                Some(1)
            );
            assert!(
                command
                    .mux()
                    .with_registry(|registry| registry
                        .session(session)
                        .is_none())
            );
            assert!(
                command
                    .command_state()
                    .poll_releases(&mut context)
                    .is_pending()
            );
            driver.shutdown();
        })
        .unwrap();
    }

    /// Locks the process order by the values the production turn actually executes.
    #[test]
    fn process_turn_stage_order_is_frozen() {
        assert_eq!(
            PROCESS_TURN,
            [
                ProcessStage::PublishOutbox,
                ProcessStage::Wait,
                ProcessStage::BeginTurn,
                ProcessStage::Signals,
                ProcessStage::Peers,
                ProcessStage::RetirePeers,
                ProcessStage::PublishOutbox,
            ],
        );
    }

    #[test]
    fn peer_quota_leaves_backlog_while_endpoint_work_still_runs() {
        use std::cell::Cell;
        use std::rc::Rc;

        use soma_turn::scope::Scope;

        use crate::core::test_support;
        use crate::phases::{ENDPOINT, PEER};
        run_role(|| async {
            let mut driver = RoleDriver::start(test_support::test_core()).unwrap();
            let mut remotes = Vec::new();
            for _ in 0..PEER_DISPATCH_QUANTUM + 2 {
                let (stream, mut remote) = StdUnixStream::pair().unwrap();
                driver
                    .peers_mut()
                    .add_peer_fd(stream.into())
                    .unwrap();
                remote
                    .write_all(b"x")
                    .unwrap();
                remotes.push(remote);
            }
            // Every session reads and reports before any report is serviced.
            timeout(Duration::from_secs(2), async {
                while driver
                    .peers_mut()
                    .ready_len()
                    < remotes.len()
                {
                    driver
                        .wait_for_progress()
                        .await
                        .unwrap();
                    driver
                        .scheduler
                        .begin_turn();
                    driver.drain_phase(PEER);
                }
            })
            .await
            .unwrap();
            assert_eq!(driver.dispatch_peer_turn(), PEER_DISPATCH_QUANTUM);
            assert_eq!(
                driver
                    .peers_mut()
                    .ready_len(),
                2,
                "reports beyond the quantum wait for the next turn"
            );
            let mut scope = Scope::default();
            // The test and its phase task share the observation counter only.
            let ran = Rc::new(Cell::new(0));
            let task_ran = Rc::clone(&ran);
            driver
                .root()
                .spawner()
                .spawn(&mut scope, "endpoint-work", ENDPOINT, async move {
                    task_ran.set(task_ran.get() + 1);
                });
            driver
                .scheduler
                .begin_turn();
            assert_eq!(driver.drain_phase(ENDPOINT), 1);
            assert_eq!(ran.get(), 1, "peer backlog starved endpoint work");
            assert_eq!(driver.dispatch_peer_turn(), 2, "the backlog is serviced next turn");
            driver.shutdown();
        })
        .unwrap();
    }

    #[test]
    fn phase_io_loops_defer_requeues() {
        use std::cell::Cell;
        use std::rc::Rc;

        use soma_turn::scope::Scope;

        use crate::core::test_support;
        use crate::phases::ENDPOINT;
        run_role(|| async {
            let mut driver = RoleDriver::start(test_support::test_core()).unwrap();
            let mut scope = Scope::default();
            // The task and assertion share a count, not a mutable scheduler reference.
            let polls = Rc::new(Cell::new(0));
            let task_polls = Rc::clone(&polls);
            driver
                .root()
                .spawner()
                .spawn_io_loop(
                    &mut scope,
                    "self-waking-io",
                    ENDPOINT,
                    poll_fn(move |context| {
                        task_polls.set(task_polls.get() + 1);
                        context
                            .waker()
                            .wake_by_ref();
                        Poll::Pending
                    }),
                );
            driver
                .scheduler
                .begin_turn();
            assert_eq!(driver.drain_phase(ENDPOINT), 1);
            assert_eq!(driver.drain_phase(ENDPOINT), 0, "I/O loop ran twice in one turn");
            assert_eq!(polls.get(), 1);
            driver
                .scheduler
                .begin_turn();
            assert_eq!(driver.drain_phase(ENDPOINT), 1);
            assert_eq!(polls.get(), 2, "deferred I/O loop did not run next turn");
            scope.close();
            driver.shutdown();
        })
        .unwrap();
    }

    /// Runnable backlog is bounded by the same data quantum as the former endpoint route.
    #[test]
    fn phase_quota_preserves_fifo_backlog() {
        use std::cell::RefCell;
        use std::rc::Rc;

        use soma_turn::scope::Scope;

        use crate::core::test_support;
        use crate::phases::ENDPOINT;

        run_role(|| async {
            let mut driver = RoleDriver::start(test_support::test_core()).unwrap();
            let root = driver.root();
            let mut scope = Scope::default();
            // The test and tasks share only the ordered results.
            let trace = Rc::new(RefCell::new(Vec::new()));
            for index in 0..DATA_DISPATCH_QUANTUM + 2 {
                let task_trace = Rc::clone(&trace);
                root.spawner()
                    .spawn(&mut scope, "quota-work", ENDPOINT, async move {
                        task_trace
                            .borrow_mut()
                            .push(index);
                    });
            }
            driver
                .scheduler
                .begin_turn();
            assert_eq!(driver.drain_phase(ENDPOINT), DATA_DISPATCH_QUANTUM);
            assert_eq!(*trace.borrow(), (0..DATA_DISPATCH_QUANTUM).collect::<Vec<_>>());
            driver
                .scheduler
                .begin_turn();
            assert_eq!(driver.drain_phase(ENDPOINT), 2);
            assert_eq!(*trace.borrow(), (0..DATA_DISPATCH_QUANTUM + 2).collect::<Vec<_>>());
            assert_eq!(driver.drain_phase(ENDPOINT), 0);
            driver.shutdown();
        })
        .unwrap();
    }

    #[test]
    fn deadline_callback_can_rearm_and_release_a_parser_before_the_next_turn() {
        use soma_emulator::emulator_timer::{EmulatorTimer, EmulatorTimerOwner, ParserTimer};
        use soma_emulator::input::parser::input_parser::InputOwner;
        use soma_emulator::input::parser::input_parser_handle::InputParserHandle;

        use crate::core::test_support;

        run_role(|| async {
            let mut driver = RoleDriver::start(test_support::test_core()).unwrap();
            let root = driver
                .io
                .core
                .shared_state();
            let core = root.as_ref();
            let mut parser = Some(
                core.server_borrow()
                    .with_input(None, |input| InputParserHandle::new(input, InputOwner::default())),
            );
            let input_owner = parser
                .as_ref()
                .unwrap()
                .owner();
            let parser_owner = EmulatorTimerOwner::Parser(input_owner);
            let ground = EmulatorTimer::Parser(ParserTimer::Ground);
            let ui = core.ui_borrow();
            let parser_timers = ui
                .emulator()
                .timers();
            let server_timers = core
                .server_borrow()
                .timers();
            let order = server_timers.new_order();
            let now = server_timers.now();
            server_timers.arm(ServerTimerOwner::Server, ServerTimer::Tidy, order, now);
            parser_timers.arm(parser_owner, ground, server_timers.new_order(), now);
            let mut trace = Vec::new();
            assert_eq!(
                driver.dispatch_deadline_turn(|_io, due| {
                    let RoleDue::Server(due) = due else {
                        panic!("only server timers are armed");
                    };
                    trace.push(due.kind);
                    assert_eq!(due.kind, ServerTimer::Tidy);
                    server_timers.arm(ServerTimerOwner::Server, due.kind, order, now);
                    core.server_borrow()
                        .with_input(None, |input| {
                            parser
                                .take()
                                .unwrap()
                                .release(input)
                        });
                    assert_eq!(
                        ui.emulator()
                            .with_input_parser(input_owner, |_| ()),
                        None
                    );
                    assert!(!parser_timers.is_armed(parser_owner, ground));
                }),
                1
            );
            assert_eq!(
                driver.dispatch_deadline_turn(|_io, due| {
                    let RoleDue::Server(due) = due else {
                        panic!("only server timers are armed");
                    };
                    trace.push(due.kind);
                    assert!(!server_timers.disarm(due.owner, due.kind));
                }),
                1
            );
            assert_eq!(trace, [ServerTimer::Tidy, ServerTimer::Tidy]);
            driver.shutdown();
        })
        .unwrap();
    }

    mod job_registry {
        use soma_id::identity::JobId;

        use super::*;

        /// Given no jobs, when a context queries or mutates a missing job, then the registry stays empty.
        #[test]
        fn operations_on_a_missing_job_leave_the_registry_empty() {
            use crate::core::test_support;
            // Given
            let mut state = IoState::new(test_support::test_core(), Scheduler::new(PHASE_COUNT).spawner());
            let missing = JobId::new(1).expect("nonzero job id");

            // When
            let context = state.context();
            context.with_jobs(|jobs| {
                apply_job_request(jobs, JobRequest::Close(missing));
                jobs.write(missing, b"input-\xff");
            });

            // Then
            context.with_jobs(|jobs| {
                assert_eq!(jobs.status(missing), None);
                assert_eq!(jobs.take_output(missing), None);
                assert_eq!(jobs.take_lines(missing), None);
                assert!(jobs.is_empty());
            });
        }

        /// Root access neither borrows the driver nor retains a registry guard between synchronous operations.
        #[test]
        fn root_and_driver_views_release_the_shared_jobs_between_operations() {
            use soma_job::job_launch;

            use crate::core::test_support;

            let owner = test_support::test_core();
            let root = owner.shared_state();
            let mut state = IoState::new(owner, Scheduler::new(PHASE_COUNT).spawner());
            let context = state.context();
            assert!(
                root.server_io()
                    .with_jobs(|jobs| job_launch::admit_launch(jobs).is_some())
            );
            context.with_jobs(job_kill_all);
            assert!(
                root.server_io()
                    .with_jobs(|jobs| job_launch::admit_launch(jobs).is_none())
            );
            assert!(context.with_jobs(|jobs| jobs.is_empty()));
        }
    }

    #[test]
    fn role_driver_signals_run_in_a_fresh_sandbox() {
        run_isolated_child(SIGNAL_CHILD_ENV, SIGNAL_CHILD_TEST);
    }

    #[test]
    fn role_driver_signal_child() -> io::Result<()> {
        use std::env;

        use crate::core::test_support;
        if env::var_os(SIGNAL_CHILD_ENV).is_none() {
            return Ok(());
        }

        use soma_runtime::bootstrap_signals::BootstrapSignals;
        let signals = BootstrapSignals::block()?;
        run_role(|| async {
            let owner = test_support::test_core();
            let expected_core = owner.handle();
            let mut driver = RoleDriver::start(owner)?;
            assert_eq!(
                driver
                    .io
                    .core
                    .handle(),
                expected_core
            );
            signals.restore()?;

            let deliveries = [
                (Signal::WINCH.as_raw(), 1),
                (Signal::CONT.as_raw(), 1),
                (Signal::TERM.as_raw(), 1),
                (Signal::USR2.as_raw(), SIGNAL_DISPATCH_QUANTUM + 2),
                (Signal::USR1.as_raw(), 1),
                (Signal::INT.as_raw(), 1),
                (Signal::HUP.as_raw(), 1),
            ];
            for (signum, count) in deliveries {
                deliver_counted_signals(signum, count);
            }

            driver
                .wait_for_progress()
                .await?;
            let mut trace = Vec::new();
            assert_eq!(driver.dispatch_signal_turn(|_io, signum| trace.push(signum))?, SIGNAL_DISPATCH_QUANTUM);
            assert_eq!(&trace[..3], &[Signal::HUP.as_raw(), Signal::INT.as_raw(), Signal::USR1.as_raw()]);
            assert!(
                trace[3..]
                    .iter()
                    .all(|signum| *signum == Signal::USR2.as_raw())
            );
            assert!(
                trace.len()
                    < deliveries
                        .iter()
                        .map(|(_, count)| count)
                        .sum::<usize>(),
                "the signal backlog drained in a single turn"
            );

            timeout(Duration::from_millis(250), driver.wait_for_progress())
                .await
                .expect("remaining signal backlog did not wake the next turn")?;
            assert_eq!(driver.dispatch_signal_turn(|_io, signum| trace.push(signum))?, 8);
            assert_eq!(
                &trace[SIGNAL_DISPATCH_QUANTUM..],
                &[
                    Signal::TERM.as_raw(),
                    Signal::CONT.as_raw(),
                    Signal::WINCH.as_raw(),
                    Signal::USR2.as_raw(),
                    Signal::USR2.as_raw(),
                    Signal::USR2.as_raw(),
                    Signal::USR2.as_raw(),
                    Signal::USR2.as_raw(),
                ]
            );
            assert_eq!(driver.dispatch_signal_turn(|_, signum| panic!("extra signal {signum}"))?, 0);

            for (signum, count) in deliveries {
                assert_eq!(
                    trace
                        .iter()
                        .filter(|&&delivered| delivered == signum)
                        .count(),
                    count,
                    "signal {signum} delivery count changed"
                );
            }

            raise(NixSignal::SIGCHLD).expect("failed to deliver child signal");
            driver
                .wait_for_progress()
                .await?;
            assert_eq!(driver.dispatch_signal_turn(|_io, signum| trace.push(signum))?, 1);
            assert_eq!(
                trace
                    .iter()
                    .filter(|signum| **signum == Signal::CHILD.as_raw())
                    .count(),
                1
            );

            prove_signal_and_endpoint_fairness(&mut driver).await?;
            Ok(())
        })?
    }

    /// A signal backlog and a live resource I/O loop must both finish inside a
    /// bounded number of driver turns, and neither route may lose a fact.
    ///
    /// Each round hands the driver one more SIGUSR2 than a single dispatch
    /// turn may take, so the endpoint route always has to advance with signals
    /// still queued behind it. The I/O loop reads a real descriptor in its home
    /// phase: ingress here is native data progress, not a test-only activation.
    async fn prove_signal_and_endpoint_fairness(driver: &mut RoleDriver) -> io::Result<()> {
        use soma_resource::kind::Fd;
        use soma_resource::port::Read as StreamRead;
        use soma_runtime::stream::fd_stream::FdStream;
        use soma_turn::scope::Scope;

        use crate::phases::ENDPOINT;

        const ROUNDS: usize = 3;
        const TURN_LIMIT: usize = 16;
        const CHUNK: &[u8] = b"native endpoint progress";

        let (endpoint_stream, mut peer) = StdUnixStream::pair()?;
        let root = driver.root();
        let mux = root.mux_borrow();
        let io = mux
            .streams()
            .io();
        let handle = io.open::<Fd>(Box::new(FdStream::new(endpoint_stream.into())?));
        let stream = io.port(handle.reference());
        let mut scope = Scope::default();
        root.spawner()
            .spawn_io_loop(
                &mut scope,
                "fairness-io",
                ENDPOINT,
                stream
                    .clone()
                    .io_loop(),
            );
        // The reader shares only the resource table, never the role root or driver.
        let reader = stream.clone();
        root.spawner()
            .spawn(&mut scope, "fairness-reader", ENDPOINT, async move {
                while let Ok(StreamRead::Data(_)) = reader
                    .read()
                    .await
                {}
            });
        // Admission wakes the driver; the first phase drain registers a read intent.
        timeout(Duration::from_millis(250), driver.wait_for_progress())
            .await
            .expect("the I/O loop and reader were not queued")?;
        driver
            .scheduler
            .begin_turn();
        driver.drain_phase(ENDPOINT);
        assert_eq!(stream.start(), stream.end());

        let mut delivered = 0;
        let mut dispatched = 0;
        let mut written = Vec::new();
        for _ in 0..ROUNDS {
            // The reader's last wish defers the I/O loop to the next turn. Run it now so it arms reactor
            // readiness while idle; a still-deferred I/O loop would end the next wait before the reactor
            // observed the write, and the first fairness turn would find no readable data.
            driver
                .scheduler
                .begin_turn();
            driver.drain_phase(ENDPOINT);
            peer.write_all(CHUNK)?;
            written.extend_from_slice(CHUNK);
            // A deferred read I/O loop or reactor readiness must request the next turn before
            // the signal backlog is introduced, so the first drain has real data to service.
            timeout(Duration::from_millis(250), driver.wait_for_progress())
                .await
                .expect("the endpoint's readiness never queued it")?;
            deliver_counted_signals(Signal::USR2.as_raw(), SIGNAL_DISPATCH_QUANTUM + 1);
            delivered += SIGNAL_DISPATCH_QUANTUM + 1;

            let mut round_settled = false;
            for turn in 1..=TURN_LIMIT {
                timeout(Duration::from_millis(250), driver.wait_for_progress())
                    .await
                    .expect("fairness round stopped making progress")?;
                driver
                    .scheduler
                    .begin_turn();

                let signals = driver.dispatch_signal_turn(|_io, signum| {
                    assert_eq!(signum, Signal::USR2.as_raw(), "fairness round dispatched a foreign signal");
                })?;
                dispatched += signals;

                let before = stream
                    .start()
                    .distance(stream.end());
                driver.drain_phase(ENDPOINT);
                let ingress = stream
                    .start()
                    .distance(stream.end());

                if turn == 1 {
                    assert_eq!(
                        signals, SIGNAL_DISPATCH_QUANTUM,
                        "a saturating backlog ignored the signal dispatch quantum"
                    );
                    assert!(dispatched < delivered, "the round's backlog drained in a single turn");
                    assert!(ingress > before, "a queued signal backlog blocked a ready native data fact");
                }
                if ingress == written.len() && dispatched == delivered {
                    round_settled = true;
                    break;
                }
            }
            assert!(round_settled, "endpoint ingress and signal backlog did not both settle in bounded turns");
            stream.with_unread(stream.start(), |bytes| {
                assert_eq!(bytes, written.as_slice(), "the phase reordered or duplicated native data");
            });
        }

        assert_eq!(dispatched, delivered, "signal facts were lost while the endpoint route ran");
        assert_eq!(driver.dispatch_signal_turn(|_, signum| panic!("extra signal {signum}"))?, 0);

        // Handle drop closes the descriptor synchronously; scope cancellation retires the tasks.
        drop(handle);
        scope.close();
        assert!(!stream.is_open(), "closed stream kept its resource entry");
        let mut byte = [0; 1];
        assert_eq!(peer.read(&mut byte)?, 0, "endpoint close left the peer descriptor open");
        Ok(())
    }

    /// An unblocked thread-directed raise completes delivery before returning, so batches cannot coalesce.
    fn deliver_counted_signals(signum: i32, count: usize) {
        let signal = NixSignal::try_from(signum).expect("invalid counted test signal");
        for _ in 0..count {
            raise(signal).expect("failed to deliver counted role signal");
        }
    }

    #[test]
    fn role_driver_supervision_runs_in_a_fresh_sandbox() {
        run_isolated_child("SOMA_WP3C_SUPERVISION_CHILD", "driver::tests::role_driver_supervision_child");
    }

    #[test]
    fn role_driver_supervision_child() -> io::Result<()> {
        use std::cell::Cell;
        use std::future::pending;
        use std::rc::Rc;
        use std::{env, hint, ptr, sync};

        use soma_turn::scope::Scope;
        use tokio::runtime;

        use crate::core::test_support;
        use crate::phases::ENDPOINT;
        if env::var_os("SOMA_WP3C_SUPERVISION_CHILD").is_none() {
            return Ok(());
        }

        use soma_runtime::bootstrap_signals::BootstrapSignals;
        let signals = BootstrapSignals::block()?;
        run_role(|| async {
            let mut driver = RoleDriver::start(test_support::test_core())?;
            signals.restore()?;

            assert!(
                timeout(Duration::from_millis(20), driver.wait_for_progress())
                    .await
                    .is_err(),
                "an idle role driver was immediately ready"
            );

            struct RuntimeDropProbe {
                drops: Rc<Cell<usize>>,
                runtime_present: Rc<Cell<bool>>,
                root: sync::Weak<CoreState>,
                model_accesses: Rc<Cell<usize>>,
            }
            impl Drop for RuntimeDropProbe {
                fn drop(&mut self) {
                    self.drops
                        .set(
                            self.drops
                                .get()
                                + 1,
                        );
                    self.runtime_present
                        .set(runtime::Handle::try_current().is_ok());
                    let root = self
                        .root
                        .upgrade()
                        .expect("role root dropped before its tasks");
                    root.mux_borrow()
                        .with_registry(|_| {
                            self.model_accesses
                                .set(
                                    self.model_accesses
                                        .get()
                                        + 1,
                                );
                        });
                }
            }

            let drops = Rc::new(Cell::new(0));
            let runtime_present = Rc::new(Cell::new(false));
            let model_accesses = Rc::new(Cell::new(0));
            let model = driver
                .io
                .core
                .handle();
            let model_address = {
                let mux = driver
                    .io
                    .core
                    .mux_borrow();
                mux.with_registry_mut(ptr::from_mut)
            };
            driver = hint::black_box(driver);
            let moved_model = driver
                .io
                .core
                .handle();
            assert_eq!(model, moved_model, "driver move changed the model handle");
            assert_eq!(
                model_address,
                {
                    let mux = driver
                        .io
                        .core
                        .mux_borrow();
                    mux.with_registry_mut(ptr::from_mut)
                },
                "driver move changed the boxed registry address"
            );
            // Owners hold their tasks in scopes; closing one reclaims its pending futures on the next drain, while the
            // role root and runtime are still alive.
            let mut scope = Scope::default();
            let root = driver.root();
            for _ in 0..2 {
                let probe = RuntimeDropProbe {
                    drops: Rc::clone(&drops),
                    runtime_present: Rc::clone(&runtime_present),
                    root: Arc::downgrade(
                        &driver
                            .io
                            .core
                            .shared_state(),
                    ),
                    model_accesses: Rc::clone(&model_accesses),
                };
                root.spawner()
                    .spawn(&mut scope, "drop-probe", ENDPOINT, async move {
                        let _probe = probe;
                        pending::<()>().await;
                    });
            }
            drop(root);
            driver
                .scheduler
                .begin_turn();
            assert_eq!(driver.drain_phase(ENDPOINT), 2);
            assert_eq!(drops.get(), 0, "a pending task was dropped before its scope closed");
            scope.close();
            driver
                .scheduler
                .begin_turn();
            driver.drain_phase(ENDPOINT);
            assert_eq!(drops.get(), 2, "closing the scope left pending tasks alive");
            assert_eq!(model_accesses.get(), 2, "the role root was gone before its tasks");
            assert!(runtime_present.get(), "tasks were dropped outside the role runtime");
            driver.shutdown();
            Ok(())
        })?
    }

    mod core_turn {
        use std::time::Duration;

        use soma_test_harness::child_test::run_isolated_child;
        use tokio::time::timeout;

        use super::super::{RoleDriver, run_role};

        const CORE_TURN_CHILD_ENV: &str = "SOMA_WP7_CORE_TURN_CHILD";
        const CORE_TURN_CHILD_TEST: &str =
            "driver::tests::core_turn::requested_core_turn_is_consumed_once_child";

        #[test]
        fn requested_core_turn_is_consumed_once() {
            run_isolated_child(CORE_TURN_CHILD_ENV, CORE_TURN_CHILD_TEST);
        }

        #[test]
        fn requested_core_turn_is_consumed_once_child() {
            use std::env;

            use crate::core::test_support;
            if env::var_os(CORE_TURN_CHILD_ENV).is_none() {
                return;
            }

            run_role(|| async {
                let mut driver =
                    RoleDriver::start(test_support::test_core()).expect("failed to start role driver");
                driver
                    .io_context()
                    .request_core_turn();

                timeout(Duration::from_millis(20), driver.wait_for_progress())
                    .await
                    .expect("requested core turn did not wake the owner")
                    .expect("requested core turn failed");
                assert!(
                    timeout(Duration::from_millis(20), driver.wait_for_progress())
                        .await
                        .is_err(),
                    "core turn request was not consumed"
                );

                driver.shutdown();
            })
            .expect("failed to create core-turn test runtime");
        }
    }

    /// Initialized process turns use the app-owned callback before entering role maintenance.
    #[test]
    fn initialized_role_uses_the_driver_signal_callback() -> io::Result<()> {
        use std::env;
        use std::time::Duration;

        use nix::sys::signal::raise;
        use soma_runtime::bootstrap_signals::BootstrapSignals;
        use tokio::time::timeout;

        use crate::core::test_support;
        use crate::driver::{RoleDriver, run_role};

        const ENV: &str = "SOMA_PROCESS_SIGNAL_CHILD";
        if env::var_os(ENV).is_none() {
            run_isolated_child(ENV, "driver::tests::initialized_role_uses_the_driver_signal_callback");
            return Ok(());
        }

        let signals = BootstrapSignals::block()?;
        run_role(|| async {
            let mut driver = RoleDriver::start(test_support::test_core())?;
            assert!(
                !driver
                    .process_mut()
                    .is_initialized()
            );
            let process = started_process(b"signal-role-test", signals.original());
            assert!(process.is_initialized());
            assert_eq!(process.original_signal_mask(), signals.original());
            driver.install_process(process, |_, signum, io| {
                assert_eq!(signum, Signal::USR1.as_raw());
                io.process()
                    .request_exit();
            });
            signals.restore()?;
            raise(NixSignal::SIGUSR1).expect("failed to deliver role signal");
            timeout(
                Duration::from_millis(250),
                driver.run_process(|_| panic!("role maintenance ran after signal requested exit")),
            )
            .await
            .expect("installed role signal callback did not request exit")?;
            assert!(
                driver
                    .process_mut()
                    .exit_requested()
            );
            driver.shutdown();
            Ok(())
        })?
    }

    mod input_dispatch {
        use soma_id::model_key::{ClientKey, PaneKey};
        use soma_turn::scheduler::Scheduler;

        use crate::core::CoreState;
        use crate::phases::PHASE_COUNT;

        /// Gives decoder callbacks a real current pane and an attached terminal client.
        fn attach_pane(core: &CoreState, client: ClientKey, name: &[u8]) -> PaneKey {
            use soma_cell::geometry::Size;
            use soma_client::client_flags::ClientFlags;
            use soma_server::{session_links, terminal_viewport};

            use crate::test_fixtures::{self, clients};

            let pane = test_fixtures::pane(
                core,
                Size {
                    width: 80,
                    height: 24,
                },
            );
            let session = clients::session(core, name);
            let mux = core.mux_borrow();
            let window = mux.with_registry(|models| {
                models
                    .pane(pane)
                    .unwrap()
                    .window_key()
                    .unwrap()
            });
            mux.with_registry_mut(|models| {
                models
                    .window_mut(window)
                    .unwrap()
                    .set_active(Some(pane))
            });
            let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
            session_links::set_current(core.server_borrow(), session, Some(link));
            core.client_borrow()
                .with_registry_and_clients_mut(|models, clients| {
                    models
                        .session_mut(session)
                        .unwrap()
                        .note_attached_client();
                    let client = clients
                        .client_mut(client)
                        .unwrap();
                    client.set_session(models.session(session));
                    client.apply_flags(ClientFlags::TERMINAL | ClientFlags::ATTACHED, ClientFlags::empty());
                });
            terminal_viewport::update_client(core.server_borrow(), client);
            pane
        }

        /// C tty-keys.c:978–1006: focus-out updates the window before notice; focus-in does so after notice.
        #[test]
        fn focus_notices_keep_their_asymmetric_order_before_input_drain() {
            use soma_client::client_flags::ClientFlags;
            use soma_client::client_view::ClientView;
            use soma_command::queue::queues::cmdq_next;
            use soma_events::event_registry::SinkKind;
            use soma_events::events::Events;
            use soma_events::payload::notification::Notification;
            use soma_mux::window::flags::PaneFlags;
            use soma_runtime::runtime_startup;
            use soma_server::event_dispatch;
            use soma_server::event_dispatch::SinkExecutor;
            use soma_server::server_borrow::ServerBorrow;
            use soma_tty::client_tty::tty::TtyFlags;

            use crate::core::test_support;
            use crate::driver::IoState;
            use crate::driver::tests::{record_trace, trace};
            use crate::test_fixtures::client_tty::Fixture;
            use crate::tty_session::TtySession;

            fn observe(server: ServerBorrow<'_>, notification: &Notification) {
                let (label, focused, pane_focused, input) = match notification.name() {
                    b"pane-focus-out" => (b"pane-out ".as_slice(), false, true, b"\x1b[O\x1b[I".as_slice()),
                    b"client-focus-out" => (b"client-out ".as_slice(), false, false, b"\x1b[O\x1b[I".as_slice()),
                    b"client-focus-in" => (b"client-in ".as_slice(), true, false, b"\x1b[I".as_slice()),
                    b"pane-focus-in" => (b"pane-in ".as_slice(), true, false, b"\x1b[I".as_slice()),
                    _ => unreachable!("only focus observers are registered"),
                };
                server
                    .clients()
                    .with_registry_and_clients_mut(|models, clients| {
                        let key = clients.client_keys()[0];
                        let client = clients
                            .client_mut(key)
                            .unwrap();
                        assert_eq!(
                            client
                                .flags()
                                .contains(ClientFlags::FOCUSED),
                            focused
                        );
                        let pane = models
                            .first_pane_key()
                            .unwrap();
                        assert_eq!(
                            models
                                .pane(pane)
                                .unwrap()
                                .flags()
                                .contains(PaneFlags::FOCUSED),
                            pane_focused
                        );
                        let tty = client.tty_mut();
                        assert!(
                            !tty.flags()
                                .contains(TtyFlags::KEY_TIMER)
                        );
                        assert_eq!(
                            tty.key_decoder_parts()
                                .3,
                            input
                        );
                    });
                record_trace(server, label);
            }
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                observe,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = Fixture::with_sinks(&SINKS);
            let core = fixture.core();
            let clients = core.client_borrow();
            let client = fixture.client_key();
            let pane = attach_pane(core, client, b"focus-notices");
            clients.with_registry_and_clients_mut(|models, clients| {
                models
                    .pane_mut(pane)
                    .unwrap()
                    .insert_flags(PaneFlags::FOCUSED);
                clients
                    .client_mut(client)
                    .unwrap()
                    .set_focused(true);
                clients
                    .client_mut(client)
                    .unwrap()
                    .tty_mut()
                    .feed_input(b"\x1b[O\x1b[I");
            });
            let mut sinks = Vec::new();
            for name in [b"pane-focus-out".as_slice(), b"client-focus-out", b"client-focus-in", b"pane-focus-in"]
            {
                sinks.push(
                    Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .add_sink(name, SinkKind::HookEvent),
                );
            }
            assert!(TtySession::next_key(core, client));
            assert!(TtySession::next_key(core, client));
            assert_eq!(trace(core.server_borrow()), b"pane-out client-out client-in pane-in ");
            fixture.with_registered_tty(|tty| {
                assert!(
                    tty.key_decoder_parts()
                        .3
                        .is_empty()
                )
            });
            for sink in sinks {
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .remove_sink(sink);
            }
            clients.with_clients_mut(|clients| {
                clients
                    .client_mut(client)
                    .unwrap()
                    .set_session(None);
            });
            let mut io = IoState::new(test_support::test_core(), Scheduler::new(PHASE_COUNT).spawner());
            assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut io.context()), 2);
            assert!(clients.with_clients_mut(|clients| clients.detach_client(client)));
            ClientView::new(clients, client).release();
            let owner = clients.with_clients_mut(|clients| {
                assert_eq!(clients.client_pins(client), Some(0));
                clients
                    .remove_client(client)
                    .unwrap()
            });
            drop(owner);
            clients
                .queue()
                .remove_client_queue(client);
        }

        /// C tty-keys.c:964–1006: production key dispatch sees the complete input after key-timer cancellation.
        #[test]
        fn prompt_key_callback_runs_before_the_decoded_bytes_are_drained() {
            use std::os::unix::net::UnixStream;
            use std::time;

            use bstr::BString;
            use soma_command::command_borrow::CommandBorrow;
            use soma_command::queue::executor::Executor;
            use soma_interaction::continuations;
            use soma_resource::kind::Tty;
            use soma_runtime::runtime_startup;
            use soma_runtime::stream::blocking_fd_stream::BlockingFdStream;
            use soma_server::event_dispatch;
            use soma_tty::client_tty::tty::TtyFlags;
            use soma_tty::keys::key_trie::KeyTrie;
            use soma_tty::tty_timer::TtyTimer;
            use soma_ui::prompt::continuation::{ConfirmBeforeState, PromptContinuation};
            use soma_ui::prompt::prompt::PromptResult;
            use soma_ui::prompt::prompt_flags::PromptFlags;
            use soma_ui::prompt::prompt_input::PromptFire;
            use soma_ui::prompt::prompt_kind::PromptKind;
            use soma_ui::status::prompt_spec::StatusPromptSpec;
            use soma_ui::status::view::{PromptAutoAccept, StatusView};

            use crate::core::test_support;
            use crate::driver::IoState;
            use crate::driver::tests::{record_trace, trace};
            use crate::test_fixtures::{self, clients, parser};
            use crate::tty_session::TtySession;

            fn observe(
                command: CommandBorrow<'_>,
                client: Option<ClientKey>,
                fire: &mut PromptFire,
            ) -> PromptResult {
                assert_eq!(
                    fire.input
                        .as_deref(),
                    Some(b"x".as_slice())
                );
                command
                    .clients()
                    .with_clients_mut(|clients| {
                        let tty = clients
                            .client_mut(client.unwrap())
                            .unwrap()
                            .tty_mut();
                        assert_eq!(
                            tty.key_decoder_parts()
                                .3,
                            b"xtail"
                        );
                        assert!(
                            !tty.flags()
                                .contains(TtyFlags::KEY_TIMER)
                        );
                        assert!(
                            !command
                                .clients()
                                .tty_timers()
                                .is_armed(
                                    tty.native()
                                        .deadline_owner()
                                        .unwrap(),
                                    TtyTimer::Key,
                                )
                        );
                    });
                record_trace(
                    command.server(),
                    fire.input
                        .as_deref()
                        .unwrap(),
                );
                PromptResult::PROMPT_CLOSE
            }
            static EXECUTOR: Executor = Executor::new(
                |id, _, _| panic!("the prompt test table binds no handler for {id:?}"),
                continuations::dispatch,
                observe,
            );

            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let io = IoState::new(
                test_support::tables_core(&EXECUTOR, &event_dispatch::SINKS),
                Scheduler::new(PHASE_COUNT).spawner(),
            );
            let root = io
                .core
                .shared_state();
            let core = root.as_ref();
            test_fixtures::initialize_options(core.mux_borrow());
            let client = clients::register_test_client(core, b"prompt-key-order");
            attach_pane(core, client, b"prompt-key-order");
            let term = test_fixtures::create_term(
                core,
                client,
                b"input-test",
                &[BString::from(b"clear=clear"), BString::from(b"cup=cursor")],
            )
            .unwrap();
            let trie = KeyTrie::for_terminal(
                core.format_borrow()
                    .characters(),
                Vec::new(),
                &term,
            );
            let (terminal, _peer) = UnixStream::pair().unwrap();
            let stream = core
                .mux_borrow()
                .streams()
                .io()
                .open::<Tty>(Box::new(BlockingFdStream::new(terminal.into())));
            core.client_borrow()
                .with_clients_mut(|clients| {
                    let tty = clients
                        .client_mut(client)
                        .unwrap()
                        .tty_mut();
                    tty.install_term(term);
                    tty.replace_key_trie(trie);
                    tty.native_mut()
                        .register(stream);
                });
            let commands = parser::parse(core.command_borrow(), b"display-message unused", None).unwrap();
            let (accept, fire) = StatusView::new(core.ui_borrow()).set_prompt(
                client,
                StatusPromptSpec {
                    target: None,
                    message: None,
                    input: None,
                    flags: PromptFlags::KEY | PromptFlags::NO_FORMAT,
                    kind: PromptKind::PROMPT_TYPE_COMMAND,
                },
                PromptContinuation::Confirm {
                    client,
                    state: ConfirmBeforeState {
                        cmdlist: commands,
                        confirm_key: b'y',
                        default_yes: false,
                    },
                },
                None,
            );
            assert_eq!(accept, PromptAutoAccept::Skip);
            assert!(fire.is_none());
            core.ui_borrow()
                .with_client_and_view_mut(client, |client, _| {
                    let tty = client.tty_mut();
                    tty.feed_input(b"xtail");
                    tty.insert_flags(TtyFlags::KEY_TIMER);
                    tty.arm_deadline(
                        core.client_borrow()
                            .tty_timers(),
                        TtyTimer::Key,
                        time::Duration::from_secs(1),
                    );
                })
                .unwrap();
            assert!(TtySession::next_key(core, client));
            assert_eq!(trace(core.server_borrow()), b"x");
            core.client_borrow()
                .with_clients_mut(|clients| {
                    let tty = clients
                        .client_mut(client)
                        .unwrap()
                        .tty_mut();
                    assert_eq!(
                        tty.key_decoder_parts()
                            .3,
                        b"tail"
                    )
                });
        }

        /// C tty-keys.c:1387–1394: request callbacks precede the live query re-check, buffer add and cancellation.
        #[test]
        fn clipboard_request_notification_can_change_whether_the_query_is_completed() {
            use std::future::{Future, poll_fn};
            use std::io::Read;
            use std::os::unix::net::UnixStream;
            use std::pin::pin;
            use std::task::Poll;
            use std::time::Duration;

            use soma_emulator::input::parser::input_parser::InputOwner;
            use soma_emulator::input::parser::input_parser_handle::InputParserHandle;
            use soma_events::event_registry::SinkKind;
            use soma_events::events::Events;
            use soma_events::payload::notification::Notification;
            use soma_resource::kind::Pty;
            use soma_runtime::runtime_startup;
            use soma_runtime::stream::pty_stream::PtyStream;
            use soma_server::event_dispatch::SinkExecutor;
            use soma_server::option_changes::OptionChanges;
            use soma_server::server_borrow::ServerBorrow;
            use soma_server::{client_terminal, event_dispatch, pane_input};
            use soma_tty::client_tty::tty::TtyFlags;
            use soma_tty::tty_timer::TtyTimer;
            use tokio::time;

            use crate::driver::tests::{record_trace, trace};
            use crate::test_fixtures::client_tty::Fixture;
            use crate::tty_session::TtySession;

            fn observe(server: ServerBorrow<'_>, _: &Notification) {
                let first = trace(server).is_empty();
                let globals = server
                    .mux()
                    .globals();
                let queried = globals
                    .global_options()
                    .borrow()
                    .get_only(b"@queried")
                    .unwrap()
                    .required_string(b"@queried")
                    == b"yes";
                server
                    .clients()
                    .with_clients_mut(|clients| {
                        let key = clients.client_keys()[0];
                        let client = clients
                            .client_mut(key)
                            .unwrap();
                        assert!(
                            client
                                .input_requests()
                                .is_empty(),
                            "request unlinked before its reply callback"
                        );
                        let tty = client.tty_mut();
                        assert!(
                            !tty.flags()
                                .contains(TtyFlags::KEY_TIMER)
                        );
                        let owner = tty
                            .native()
                            .deadline_owner()
                            .unwrap();
                        assert!(
                            server
                                .clients()
                                .tty_timers()
                                .is_armed(owner, TtyTimer::Clipboard)
                        );
                        assert_eq!(
                            tty.key_decoder_parts()
                                .3,
                            b"\x1b]52;c;eA==\x07tail"
                        );
                        if first {
                            assert_eq!(
                                tty.flags()
                                    .contains(TtyFlags::OSC52_QUERY),
                                !queried
                            );
                            if queried {
                                tty.insert_flags(TtyFlags::OSC52_QUERY);
                            } else {
                                tty.remove_flags(TtyFlags::OSC52_QUERY);
                            }
                        }
                    });
                record_trace(server, b"x");
            }
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                observe,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            for queried_after_callback in [false, true] {
                let fixture = Fixture::with_sinks(&SINKS);
                let core = fixture.core();
                let clients = core.client_borrow();
                let mux = core.mux_borrow();
                let globals = mux.globals();
                let client = fixture.client_key();
                let pane = attach_pane(core, client, b"clipboard-request");
                globals
                    .global_options()
                    .borrow_mut()
                    .set_string(
                        b"@queried",
                        if queried_after_callback {
                            b"yes".as_slice()
                        } else {
                            b"no".as_slice()
                        },
                        false,
                    );
                globals
                    .global_options()
                    .borrow_mut()
                    .set_number(b"set-clipboard", 2);
                globals
                    .global_options()
                    .borrow_mut()
                    .set_number(b"get-clipboard", 3);
                OptionChanges::new(core.server_borrow()).refresh_emulator_settings();
                clients.with_clients_mut(|clients| {
                    let tty = clients
                        .client_mut(client)
                        .unwrap()
                        .tty_mut();
                    tty.insert_flags(TtyFlags::STARTED);
                    tty.term_mut()
                        .apply(b"Ms=M%p1%s;%p2%s;", false);
                });
                let parser = core
                    .server_borrow()
                    .with_input(None, |input| InputParserHandle::new(input, InputOwner::Pane(pane)));
                mux.with_registry_and_screens_mut(|_, screens| {
                    assert!(
                        screens
                            .get_mut(pane)
                            .unwrap()
                            .install_input_parser(parser)
                            .is_none()
                    );
                });
                let (endpoint, mut reply_peer) = UnixStream::pair().unwrap();
                reply_peer
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let handle = core
                    .mux_borrow()
                    .streams()
                    .io()
                    .open::<Pty>(Box::new(PtyStream::new(endpoint.into()).unwrap()));
                let pty = handle.reference();
                mux.with_pane_process_mut(pane, |record| {
                    record
                        .io_mut()
                        .install_pty(
                            handle,
                            mux.streams()
                                .gates(),
                        );
                });
                pane_input::parse_buffer(core.server_borrow(), pane, b"\x1b]52;c;?\x07");
                // A pane request and the user's paste-buffer query have independent lifetimes.
                client_terminal::clipboard_query(core.server_borrow(), client);
                let owner = clients.with_clients_mut(|clients| {
                    let tty = clients
                        .client_mut(client)
                        .unwrap()
                        .tty_mut();
                    if queried_after_callback {
                        tty.remove_flags(TtyFlags::OSC52_QUERY);
                    }
                    tty.insert_flags(TtyFlags::KEY_TIMER);
                    tty.feed_input(b"\x1b]52;c;eA==\x07tail");
                    tty.native()
                        .deadline_owner()
                        .unwrap()
                });
                assert!(
                    clients
                        .tty_timers()
                        .is_armed(owner, TtyTimer::Clipboard)
                );
                let sink = Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(b"paste-buffer-changed", SinkKind::HookEvent);
                assert!(TtySession::next_key(core, client));
                let calls = trace(core.server_borrow()).len();
                assert_eq!(calls, if queried_after_callback { 2 } else { 1 });
                let formats = core.format_borrow();
                assert_eq!(
                    formats
                        .buffers()
                        .buffers()
                        .len(),
                    calls
                );
                runtime.block_on(async {
                    let pty = core
                        .mux_borrow()
                        .streams()
                        .io()
                        .port(pty);
                    let mut io_loop = pin!(
                        pty.clone()
                            .io_loop()
                    );
                    time::timeout(
                        Duration::from_secs(2),
                        poll_fn(|context| {
                            let _ = io_loop
                                .as_mut()
                                .poll(context);
                            if pty.pending_write() == 0 {
                                Poll::Ready(())
                            } else {
                                Poll::Pending
                            }
                        }),
                    )
                    .await
                    .expect("pane reply did not flush");
                });
                let mut reply = [0; 12];
                reply_peer
                    .read_exact(&mut reply)
                    .unwrap();
                assert_eq!(&reply, b"\x1b]52;c;eA==\x07");
                assert_eq!(
                    clients
                        .tty_timers()
                        .is_armed(owner, TtyTimer::Clipboard),
                    !queried_after_callback
                );
                clients.with_clients_mut(|clients| {
                    let tty = clients
                        .client_mut(client)
                        .unwrap()
                        .tty_mut();
                    assert!(
                        !tty.flags()
                            .contains(TtyFlags::OSC52_QUERY)
                    );
                    assert_eq!(
                        tty.key_decoder_parts()
                            .3,
                        b"tail"
                    );
                });
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .remove_sink(sink);
            }
        }

        /// C tty-keys.c:1387–1394,1006: a reentrant removal must not cancel or drain a replacement client.
        #[test]
        fn clipboard_callback_removal_does_not_commit_to_a_reused_client_slot() {
            use std::os::unix::net::UnixStream;
            use std::rc::Rc;

            use soma_client::client_messages::ClientIdentify;
            use soma_client::client_view::ClientView;
            use soma_client::lifecycle;
            use soma_events::event_registry::SinkKind;
            use soma_events::events::Events;
            use soma_events::payload::notification::Notification;
            use soma_resource::io::Io;
            use soma_runtime::runtime_startup;
            use soma_server::event_dispatch::SinkExecutor;
            use soma_server::server_borrow::ServerBorrow;
            use soma_server::{client_lifecycle, event_dispatch};
            use soma_tmux_transport::peers::Peers;
            use soma_tty::client_tty::tty::TtyFlags;
            use soma_turn::scheduler::{Phase, Scheduler};

            use crate::driver::tests::{record_trace, trace};
            use crate::test_fixtures::client_tty::Fixture;
            use crate::tty_session::TtySession;

            fn observe(server: ServerBorrow<'_>, _: &Notification) {
                let clients = server.clients();
                let client = clients.with_clients(|clients| clients.client_keys()[0]);
                clients.with_clients_mut(|clients| {
                    let tty = clients
                        .client_mut(client)
                        .unwrap()
                        .tty_mut();
                    assert!(
                        tty.flags()
                            .contains(TtyFlags::OSC52_QUERY)
                    );
                    assert_eq!(
                        tty.key_decoder_parts()
                            .3,
                        b"\x1b]52;c;eA==\x07"
                    );
                    assert!(clients.detach_client(client));
                });
                ClientView::new(clients, client).release();
                assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(0));
                client_lifecycle::free_deferred(server, client);

                let (socket, _peer) = UnixStream::pair().unwrap();
                // The replacement's peer is never serviced, so a table of its own will do.
                let scheduler = Scheduler::new(1);
                use soma_runtime::fd::ReactorOpener;

                let mut peers = Peers::new(Rc::new(Io::new(&ReactorOpener)), scheduler.spawner(), Phase::new(0));
                let replacement = lifecycle::create_client_from_fd(clients, socket.into(), &mut peers);
                client_lifecycle::initialize_view(server, replacement);
                let identity = ClientIdentify::new(clients, replacement);
                identity.ttyname(b"replacement");
                let _ = identity.finish();
                clients.with_clients_mut(|clients| {
                    let tty = clients
                        .client_mut(replacement)
                        .unwrap()
                        .tty_mut();
                    tty.insert_flags(TtyFlags::OSC52_QUERY | TtyFlags::KEY_TIMER);
                    tty.feed_input(b"replacement-input");
                });
                record_trace(server, b"replaced");
            }
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                observe,
                event_dispatch::hook_monitor,
                event_dispatch::wait_for,
            );
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = Fixture::with_sinks(&SINKS);
            let core = fixture.core();
            let clients = core.client_borrow();
            let client = fixture.client_key();
            attach_pane(core, client, b"clipboard-removal");
            fixture.with_registered_tty(|tty| {
                tty.insert_flags(TtyFlags::OSC52_QUERY | TtyFlags::KEY_TIMER);
                tty.feed_input(b"\x1b]52;c;eA==\x07");
            });
            let sink = Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(b"paste-buffer-changed", SinkKind::HookEvent);
            assert!(TtySession::next_key(core, client));
            assert!(!TtySession::next_key(core, client));
            assert_eq!(trace(core.server_borrow()), b"replaced");
            let replacement = clients.with_clients(|clients| clients.client_keys()[0]);
            assert_ne!(replacement, client);
            clients.with_clients_mut(|clients| {
                assert!(
                    clients
                        .client(client)
                        .is_none()
                );
                let tty = clients
                    .client_mut(replacement)
                    .unwrap()
                    .tty_mut();
                assert!(
                    tty.flags()
                        .contains(TtyFlags::OSC52_QUERY | TtyFlags::KEY_TIMER)
                );
                assert_eq!(
                    tty.key_decoder_parts()
                        .3,
                    b"replacement-input"
                );
            });
            Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .remove_sink(sink);
        }

        /// C tty-keys.c:1787–1788: even an unchanged valid colour reply propagates the session theme.
        #[test]
        fn unchanged_colour_reply_still_marks_the_session_panes_for_theme_update() {
            use soma_cell::geometry::Size;
            use soma_colour::colour::Colour;
            use soma_emulator::pane_screens;
            use soma_runtime::runtime_startup;
            use soma_server::session_links;
            use soma_tty::client_tty::tty::TtyFlags;

            use crate::test_fixtures::client_tty::Fixture;
            use crate::test_fixtures::{self, clients};
            use crate::tty_session::TtySession;

            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = Fixture::new();
            let core = fixture.core();
            let mux = core.mux_borrow();
            let clients = core.client_borrow();
            let client = fixture.client_key();
            let pane = test_fixtures::pane(
                core,
                Size {
                    width: 80,
                    height: 24,
                },
            );
            let session = clients::session(core, b"colour-reply");
            let window = mux.with_registry(|registry| {
                registry
                    .pane(pane)
                    .unwrap()
                    .window_key()
                    .unwrap()
            });
            let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
            session_links::set_current(core.server_borrow(), session, Some(link));
            clients.with_registry_and_clients_mut(|models, clients| {
                clients
                    .client_mut(client)
                    .unwrap()
                    .set_session(models.session(session));
            });
            clients.with_clients_mut(|clients| {
                let tty = clients
                    .client_mut(client)
                    .unwrap()
                    .tty_mut();
                let _ = tty.record_colours(TtyFlags::empty(), Some(Colour::Rgb(0x11, 0x22, 0x33)), None);
                tty.insert_flags(TtyFlags::WAIT_FOREGROUND);
                tty.feed_input(b"\x1b]10;#112233\x07");
            });
            mux.screens()
                .remove_flags(pane, pane_screens::ScreenFlags::THEMECHANGED);

            assert!(TtySession::next_key(core, client));

            assert!(
                mux.screens()
                    .flags(pane)
                    .contains(pane_screens::ScreenFlags::THEMECHANGED)
            );
            clients.with_clients_mut(|clients| {
                let tty = clients
                    .client_mut(client)
                    .unwrap()
                    .tty_mut();
                assert_eq!(tty.reported_colours(), (Some(Colour::Rgb(0x11, 0x22, 0x33)), None));
                assert!(
                    !tty.flags()
                        .contains(TtyFlags::WAIT_FOREGROUND)
                );
                assert!(
                    tty.key_decoder_parts()
                        .3
                        .is_empty()
                );
            });
        }

        #[test]
        fn no_session_discards_all_input_without_applying_replies() {
            use soma_cell::geometry::Size;
            use soma_runtime::runtime_startup;
            use soma_tty::client_tty::tty::TtyFlags;

            use crate::test_fixtures::client_tty::Fixture;
            use crate::tty_session::TtySession;

            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = Fixture::new();
            let flags = TtyFlags::KEY_TIMER | TtyFlags::WINSIZE_QUERY;
            fixture.with_registered_tty(|tty| {
                tty.insert_flags(flags);
                tty.feed_input(b"\x1b[8;17;61t\x1b[Oremaining");
            });
            assert!(TtySession::next_key(fixture.core(), fixture.client_key()));
            fixture.with_registered_tty(|tty| {
                assert!(
                    tty.key_decoder_parts()
                        .3
                        .is_empty()
                );
                assert_eq!(tty.flags(), TtyFlags::WINSIZE_QUERY);
                assert_eq!(
                    tty.size(),
                    Size {
                        width: 80,
                        height: 24
                    }
                );
            });
            assert!(!TtySession::next_key(fixture.core(), fixture.client_key()));
        }

        /// Given two size replies, when one key is consumed, then the second reply and the input allocation survive.
        #[test]
        fn consuming_a_reply_preserves_the_remaining_input_and_capacity() {
            use soma_cell::geometry::Size;
            use soma_runtime::runtime_startup;
            use soma_tty::client_tty::tty::TtyFlags;

            use crate::test_fixtures::client_tty::Fixture;
            use crate::test_fixtures::clients;
            use crate::tty_session::TtySession;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut fixture = Fixture::new();
            let root = fixture
                .core()
                .shared_state();
            let core = root.as_ref();
            let session = clients::session(core, b"size-replies");
            core.client_borrow()
                .with_registry_and_clients_mut(|models, clients| {
                    clients
                        .client_mut(fixture.client_key())
                        .unwrap()
                        .set_session(models.session(session));
                });
            let capacity = fixture.with_registered_tty(|tty| {
                tty.insert_flags(TtyFlags::WINSIZE_QUERY);
                tty.feed_input(b"\x1b[8;24;80t\x1b[4;480;640t");
                let (_, _, _, input) = tty.key_decoder_parts();
                input.capacity()
            });
            // When
            let consumed = TtySession::next_key(core, fixture.client_key());
            // Then
            assert!(consumed, "complete character size reply");
            fixture.with_registered_tty(|tty| {
                assert_eq!(
                    tty.key_decoder_parts()
                        .3,
                    b"\x1b[4;480;640t",
                    "only the first reply is drained"
                );
                let (_, _, _, input) = tty.key_decoder_parts();
                assert_eq!(input.capacity(), capacity, "input capacity is reused");
                assert_eq!(
                    tty.size(),
                    Size {
                        width: 80,
                        height: 24
                    },
                    "reported size committed"
                );
            });

            // A new transport epoch on the same client must not consume the old decoder's drain authority.
            core.client_borrow()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(fixture.client_key())
                        .unwrap()
                        .set_session(None);
                });
            let step = core
                .server_borrow()
                .with_terminal_input(fixture.client_key(), |input| input.prepare())
                .unwrap();
            fixture.replace_terminal();
            fixture.with_registered_tty(|tty| tty.feed_input(b"replacement"));
            let (_event, drain) = step.into_parts();
            core.server_borrow()
                .with_terminal_input(fixture.client_key(), |input| input.finish(drain));
            fixture.with_registered_tty(|tty| {
                assert_eq!(
                    tty.key_decoder_parts()
                        .3,
                    b"\x1b[4;480;640treplacement",
                    "a replaced terminal is not drained"
                );
            });
        }
    }

    mod escape_sequences {
        #[test]
        fn colour_commit_cancels_the_timer_and_partial_input_does_not_apply() {
            use soma_cell::geometry::Size;
            use soma_colour::colour::Colour;
            use soma_config::options;
            use soma_runtime::runtime_startup;
            use soma_tty::client_tty::tty::TtyFlags;

            use crate::test_fixtures::client_tty::Fixture;
            use crate::test_fixtures::clients;
            use crate::tty_session::TtySession;
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = Fixture::new();
            let core = fixture.core();
            let escape_time = options::option_def::OptionDef::find(b"escape-time").unwrap();
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(escape_time, None);
            let session = clients::session(core, b"colours");
            core.client_borrow()
                .with_registry_and_clients_mut(|models, clients| {
                    clients
                        .client_mut(fixture.client_key())
                        .unwrap()
                        .set_session(models.session(session));
                });
            fixture.with_registered_tty(|tty| {
                tty.insert_flags(TtyFlags::WAIT_FOREGROUND | TtyFlags::KEY_TIMER);
                tty.feed_input(b"\x1b]10;rgb:0000/0000/0000");
            });
            assert!(!TtySession::next_key(core, fixture.client_key()));
            fixture.with_registered_tty(|tty| {
                assert_eq!(tty.reported_colours(), (None, None));
                assert!(
                    tty.flags()
                        .contains(TtyFlags::WAIT_FOREGROUND | TtyFlags::KEY_TIMER)
                );
                tty.feed_input(b"\x07");
            });
            assert!(TtySession::next_key(core, fixture.client_key()));
            fixture.with_registered_tty(|tty| {
                assert!(
                    tty.key_decoder_parts()
                        .3
                        .is_empty()
                );
                assert_eq!(tty.reported_colours(), (Some(Colour::Rgb(0, 0, 0)), None));
                assert!(
                    !tty.flags()
                        .intersects(TtyFlags::KEY_TIMER | TtyFlags::WAIT_FOREGROUND)
                );
                assert_eq!(
                    tty.size(),
                    Size {
                        width: 80,
                        height: 24
                    }
                );
            });
        }
    }
}
