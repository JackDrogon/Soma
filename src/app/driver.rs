use std::future::{Future, poll_fn};
use std::io;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use tokio::runtime::Runtime;
use tokio::task::{AbortHandle, JoinError, JoinSet, LocalSet};
use tokio::time::{Instant, timeout_at};

use crate::app::endpoint_owner::EndpointOwner;
use crate::app::resource_census::visit_owned_endpoints;
use crate::app::role::client::client_dispatch;
use crate::app::role::server::server_handle_tidy_due;
use crate::app::{CoreOwner, core::CoreState};
use crate::client::file::{
    ClientFiles, file_retry_pending_pushes, file_service_io, file_shutdown_begin, file_shutdown_completion_ready,
};
use crate::client::{ClientTtyEvents, from_terminal};
use crate::client::{FileDriverEvent, FileEventReceiver, FileEventSender, file_event_channel};
use crate::command::flow::run_shell::cmd_run_shell_handle_deadline;
use crate::command::format_jobs::start as format_job_start;
use crate::command::interaction::key_dispatch::{server_client_click_deadline, server_client_handle_key};
use crate::command::interaction::mode::copy::window_copy_handle_deadline;
use crate::command::interaction::mode::panes::window_panes_handle_deadline;
use crate::command::pane::pipe::pipe_pane_endpoint_event;
use crate::command::queue::queues::CommandQueues;
use crate::control::{self, ControlEndpointOutcome};
use crate::deadline::{DeadlineKind, DeadlineOwner, DueDeadline};
use crate::emulator::input::input_handle_deadline;
use crate::emulator::screen_write::screen_write_handle_synchronized_output_due;
use crate::format::{FormatStartRequest, format_shutdown_jobs};
use crate::kernel::DeferredFree;
use crate::kernel::model_key::{ClientFileKey, ClientKey, WindowKey};
use crate::mux::window::Panes;
use crate::platform::log::LogBytes;
use crate::process::Process;
use crate::process::{JobDriverEvent, JobEventReceiver, JobEventSender, ProcessIo, job_event_channel};
use crate::process::{JobRegistry, JobRequest, apply_job_request, job_kill_all};
use crate::runtime::SignalReceivers;
use crate::runtime::flow::{
    DataEntryReceiver, DataEntrySender, IoTaskExit, ResourceEpoch, TryDataEntry, data_entry,
};
use crate::runtime::{EndpointEvent, EndpointReadyQueue};
use crate::runtime::{IoContext, IoResources, IoTaskKind, TaskFailure, TaskMetadata, TrackTaskError};
use crate::server::terminal_viewport::screen_write_handle_offset_due;
use crate::server::{ServerIo, server_client_handle_redraw_due, server_client_lost};
use crate::tmux_transport::{
    AcceptedInput, AcceptedInputReceiver, AcceptedInputSender, PeerId, PeerMessage, PeerWrite, Peers,
    accepted_input_channel,
};
use crate::tty::TtyOutputCommand;
use crate::tty::driver::{
    TtyDriverEvent, TtyEventReceiver, TtyEventSender, TtyTerminalCause, tty_event_channel,
};
use crate::ui::mode::clock::window_clock_handle_deadline;
use crate::ui::status::status_handle_deadline;

pub(crate) const SIGNAL_DISPATCH_QUANTUM: usize = 64;
pub(crate) const DATA_DISPATCH_QUANTUM: usize = 64;
pub(crate) const DEADLINE_DISPATCH_QUANTUM: usize = 64;
pub(crate) const JOIN_DISPATCH_QUANTUM: usize = 64;
pub(crate) const PEER_DISPATCH_QUANTUM: usize = 64;
pub(crate) const PENDING_WORK_DISPATCH_QUANTUM: usize = 64;
pub(crate) const SHUTDOWN_OWNER_DEADLINE: Duration = Duration::from_secs(5);

/// Completeness contract for every role census, in stable coverage-bit and report order.
#[cfg(soma_internal_resource_probe)]
pub(crate) const OWNER_FAMILIES: [crate::runtime::census::OwnerFamily; 12] = [
    crate::runtime::census::OwnerFamily::RESOURCES,
    crate::runtime::census::OwnerFamily::PUBLIC_FLOW,
    crate::runtime::census::OwnerFamily::ENDPOINT,
    control::ControlClients::CENSUS_FAMILY,
    JobRegistry::CENSUS_FAMILY,
    ClientFiles::CENSUS_FAMILY,
    Peers::CENSUS_FAMILY,
    crate::tty::Tty::CENSUS_FAMILY,
    crate::runtime::census::OwnerFamily::TRANSIT,
    crate::runtime::census::OwnerFamily::TRANSPORT_LOCALS,
    crate::runtime::census::OwnerFamily::OWNER_CHANNELS,
    crate::app::resource_census::SCM_RIGHTS,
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
    let runtime = build_role_runtime(crate::runtime::build_current_thread)?;
    let local = LocalSet::new();
    Ok(runtime.block_on(local.run_until(role_main())))
}

fn build_role_runtime(builder: impl FnOnce() -> io::Result<Runtime>) -> io::Result<Runtime> {
    builder()
}

/// Driver-owned transport roots, local task supervision, event routes and pending handoffs for one role.
/// Fused endpoints remain with model owners; their queues store only readiness identities.
/// Field drop order releases peers, resources, channels and tasks before the final root owner;
/// dropping this value is not a substitute for the driver's explicit async shutdown.
pub(crate) struct IoState {
    // Peers release their socket holds before the resource table drops.
    peers: Peers,
    process: Process,
    signal_callback: Option<SignalCallback>,
    resources: IoResources,
    data_sender: DataEntrySender,
    data_receiver: DataEntryReceiver,
    accepted_input_sender: AcceptedInputSender,
    accepted_input_receiver: AcceptedInputReceiver,
    pending_accepted_input: Option<AcceptedInput>,
    tty_event_sender: TtyEventSender,
    tty_event_receiver: TtyEventReceiver,
    pending_tty_event: Option<TtyDriverEvent>,
    job_event_sender: JobEventSender,
    job_event_receiver: JobEventReceiver,
    pending_job_event: Option<JobDriverEvent>,
    file_event_sender: FileEventSender,
    file_event_receiver: FileEventReceiver,
    pending_file_event: Option<FileDriverEvent>,
    // WP7 owners (pane PTY, pipe-pane, control) have no task: the core does
    // their I/O itself, for the endpoints whose readiness queued them here.
    endpoint_ready: Arc<EndpointReadyQueue>,
    // IPC peer sockets are fused the same way; their service runs dispatch
    // callbacks that need the whole driver, so they queue separately.
    peer_ready: Arc<EndpointReadyQueue>,
    jobs: JobRegistry,
    tasks: JoinSet<IoTaskExit>,
    core_turn_requested: bool,
    // Dropped last so every task, resource, and channel is gone
    // before its binding is removed and the role root is destroyed.
    core: CoreOwner,
}

impl IoState {
    /// Takes ownership of the root and creates empty transport tables, local tasks and role event routes.
    pub(super) fn new(core: CoreOwner) -> Self {
        let (data_sender, data_receiver) = data_entry();
        let (accepted_input_sender, accepted_input_receiver) = accepted_input_channel();
        let (tty_event_sender, tty_event_receiver) = tty_event_channel();
        let (job_event_sender, job_event_receiver) = job_event_channel();
        let (file_event_sender, file_event_receiver) = file_event_channel();
        let peer_ready = Arc::default();
        Self {
            peers: Peers::new(Arc::clone(&peer_ready)),
            process: Process::default(),
            signal_callback: None,
            resources: IoResources::default(),
            data_sender,
            data_receiver,
            accepted_input_sender,
            accepted_input_receiver,
            pending_accepted_input: None,
            tty_event_sender,
            tty_event_receiver,
            pending_tty_event: None,
            job_event_sender,
            job_event_receiver,
            pending_job_event: None,
            file_event_sender,
            file_event_receiver,
            pending_file_event: None,
            endpoint_ready: Arc::default(),
            peer_ready,
            jobs: JobRegistry::default(),
            tasks: JoinSet::new(),
            core_turn_requested: false,
            core,
        }
    }

    /// Splits disjoint I/O facilities into a temporary synchronous view without the role root.
    /// The view borrows this state; it neither transfers resource ownership nor drives async waiting.
    pub(crate) fn context(&mut self) -> ServerIo<'_> {
        self.context_and_peers()
            .0
    }

    /// Borrows runtime facilities and the peer table separately so endpoints receive peers explicitly.
    pub(crate) fn context_and_peers(&mut self) -> (ServerIo<'_>, &mut Peers) {
        let io = IoContext::new(
            &mut self.resources,
            &mut self.tasks,
            &self.data_sender,
            &self.endpoint_ready,
            &mut self.core_turn_requested,
        );
        let process = ProcessIo::new(io, &mut self.process, &mut self.jobs, &self.job_event_sender);
        (ServerIo::new(process, &self.tty_event_sender, &self.file_event_sender), &mut self.peers)
    }

    /// Borrows the listener-to-role handoff route without adding it to a domain I/O block.
    pub(super) fn accepted_input(&self) -> &AcceptedInputSender {
        &self.accepted_input_sender
    }

    /// Exclusively borrows the process role without transferring ownership.
    pub(crate) fn process(&mut self) -> &mut Process {
        &mut self.process
    }

    /// Ordinary-build twin; no resource census is evaluated without the probe cfg.
    #[cfg(not(soma_internal_resource_probe))]
    pub(crate) fn resource_snapshot(&self) {}

    /// Borrows the real flow queue pair and owners without retaining any resource.
    #[cfg(soma_internal_resource_probe)]
    pub(crate) fn resource_snapshot(&self) -> crate::runtime::census::NativeResourceSnapshot {
        // An uninitialized process role has no peer table to report yet.
        let census_peers = |census: &mut crate::runtime::census::ResourceCensus| {
            if self
                .process
                .is_initialized()
            {
                self.peers
                    .census(census);
            }
        };
        crate::app::resource_census::collect(
            &self.core,
            &self.resources,
            &self.jobs,
            census_peers,
            (&self.data_sender, &self.data_receiver),
        )
    }

    /// Polls a nonempty join set and immediately observes one completion.
    /// Unexpected emptiness or join-observation failures are returned as driver errors.
    fn poll_task_completion(&mut self, context: &mut std::task::Context<'_>) -> Poll<io::Result<()>> {
        match self
            .tasks
            .poll_join_next_with_id(context)
        {
            Poll::Ready(Some(joined)) => Poll::Ready(self.observe_join(joined)),
            Poll::Ready(None) => {
                Poll::Ready(Err(io::Error::other("nonempty JoinSet became empty without a completion")))
            }
            Poll::Pending => Poll::Pending,
        }
    }

    /// Polls and records one transport progress fact, returning `BrokenPipe` if the data route closed.
    fn poll_data(&mut self, context: &mut std::task::Context<'_>) -> Poll<io::Result<()>> {
        match self
            .data_receiver
            .poll_recv(context)
        {
            Poll::Ready(Some(fact)) => {
                self.observe_data(fact);
                Poll::Ready(Ok(()))
            }
            Poll::Ready(None) => {
                Poll::Ready(Err(io::Error::new(io::ErrorKind::BrokenPipe, "native data entry closed")))
            }
            Poll::Pending => Poll::Pending,
        }
    }

    /// Retains one owned listener handoff for admission after waiting; closed handoff returns `BrokenPipe`.
    /// A retained connection stops further polling and by itself returns `Pending` here.
    fn poll_accepted(&mut self, context: &mut std::task::Context<'_>) -> Poll<io::Result<()>> {
        if self
            .pending_accepted_input
            .is_some()
        {
            return Poll::Pending;
        }
        match self
            .accepted_input_receiver
            .poll_recv(context)
        {
            Poll::Ready(Some(accepted)) => {
                self.pending_accepted_input = Some(accepted);
                Poll::Ready(Ok(()))
            }
            Poll::Ready(None) => {
                Poll::Ready(Err(io::Error::new(io::ErrorKind::BrokenPipe, "listener handoff route closed")))
            }
            Poll::Pending => Poll::Pending,
        }
    }

    /// Retains one TTY event for synchronous dispatch; an existing event is ready without another receive.
    /// A closed TTY route returns `BrokenPipe`.
    fn poll_tty(&mut self, context: &mut std::task::Context<'_>) -> Poll<io::Result<()>> {
        if self
            .pending_tty_event
            .is_some()
        {
            return Poll::Ready(Ok(()));
        }
        match self
            .tty_event_receiver
            .poll_recv(context)
        {
            Poll::Ready(Some(event)) => {
                self.pending_tty_event = Some(event);
                Poll::Ready(Ok(()))
            }
            Poll::Ready(None) => {
                Poll::Ready(Err(io::Error::new(io::ErrorKind::BrokenPipe, "TTY driver route closed")))
            }
            Poll::Pending => Poll::Pending,
        }
    }

    /// Retains one owned job event for dispatch, reporting ready while it remains parked.
    /// A closed job route returns `BrokenPipe`.
    fn poll_job(&mut self, context: &mut std::task::Context<'_>) -> Poll<io::Result<()>> {
        if self
            .pending_job_event
            .is_some()
        {
            return Poll::Ready(Ok(()));
        }
        match self
            .job_event_receiver
            .poll_recv(context)
        {
            Poll::Ready(Some(event)) => {
                self.pending_job_event = Some(event);
                Poll::Ready(Ok(()))
            }
            Poll::Ready(None) => {
                Poll::Ready(Err(io::Error::new(io::ErrorKind::BrokenPipe, "job driver route closed")))
            }
            Poll::Pending => Poll::Pending,
        }
    }

    /// Retains one file event for dispatch, reporting ready while it remains parked.
    /// A closed file route returns `BrokenPipe`.
    fn poll_file(&mut self, context: &mut std::task::Context<'_>) -> Poll<io::Result<()>> {
        if self
            .pending_file_event
            .is_some()
        {
            return Poll::Ready(Ok(()));
        }
        match self
            .file_event_receiver
            .poll_recv(context)
        {
            Poll::Ready(Some(event)) => {
                self.pending_file_event = Some(event);
                Poll::Ready(Ok(()))
            }
            Poll::Ready(None) => {
                Poll::Ready(Err(io::Error::new(io::ErrorKind::BrokenPipe, "file driver route closed")))
            }
            Poll::Pending => Poll::Pending,
        }
    }

    /// Transfers the parked TTY event before receiving another; empty or closed routes yield `None`.
    fn take_tty_event(&mut self) -> Option<TtyDriverEvent> {
        self.pending_tty_event
            .take()
            .or_else(|| {
                self.tty_event_receiver
                    .try_recv()
                    .ok()
            })
    }

    /// Transfers the parked job event before receiving another; empty or closed routes yield `None`.
    fn take_job_event(&mut self) -> Option<JobDriverEvent> {
        self.pending_job_event
            .take()
            .or_else(|| {
                self.job_event_receiver
                    .try_recv()
                    .ok()
            })
    }

    /// Transfers the parked file event before receiving another; empty or closed routes yield `None`.
    fn take_file_event(&mut self) -> Option<FileDriverEvent> {
        self.pending_file_event
            .take()
            .or_else(|| {
                self.file_event_receiver
                    .try_recv()
                    .ok()
            })
    }

    /// Settles one task's metadata and records its exit fence or cancellation/panic failure.
    /// Stale epochs cannot fault current resources. A current active-TTY failure is published to
    /// its owner; missing metadata, failed restoration or failure publication returns an error.
    /// Protocol validation failures from a successful exit remain recorded in the resource table.
    /// # Errors
    /// Reports missing task metadata, failed TTY restoration or failure publication.
    fn observe_join(
        &mut self,
        joined: std::result::Result<(tokio::task::Id, IoTaskExit), JoinError>,
    ) -> io::Result<()> {
        // Step 1: settle normal exits before classifying failed task joins.
        match joined {
            Ok((task, exit)) => {
                self.resources
                    .task_metadata(task)
                    .ok_or_else(|| io::Error::other("joined task has no metadata"))?;
                let _ = self
                    .resources
                    .observe_task_exit(task, exit);
            }
            Err(error) => {
                self.observe_failed_join(error)?;
            }
        }
        Ok(())
    }

    /// Records failed-task metadata before publishing a current TTY failure.
    /// Stale epochs do not affect a replacement owner.
    ///
    /// # Errors
    /// Reports missing metadata, failed restoration or an undeliverable TTY failure.
    fn observe_failed_join(&mut self, error: JoinError) -> io::Result<()> {
        // Step 1: settle the task obligation even when its owner has already retired.
        let task = error.id();
        let task_kind = self
            .resources
            .task_metadata(task)
            .ok_or_else(|| io::Error::other("failed task has no metadata"))?
            .kind();
        let failure = if error.is_cancelled() {
            TaskFailure::Cancelled
        } else if error.is_panic() {
            TaskFailure::Panicked
        } else {
            TaskFailure::JoinError
        };
        let (metadata, stale) = self
            .resources
            .observe_task_failure(task, failure)
            .map_err(|_| io::Error::other("failed task has no metadata"))?;
        // Step 2: restoration failure is fatal; active TTY failure goes to its owner.
        if task_kind == IoTaskKind::QuiesceTask {
            return Err(io::Error::other("tracked TTY restoration task failed"));
        }
        if task_kind == IoTaskKind::ChunkedWriter && !stale {
            let event = TtyDriverEvent::Terminal {
                source: metadata.source(),
                cause: TtyTerminalCause::Failed(io::ErrorKind::Other, None),
            };
            match self
                .tty_event_sender
                .try_send(event)
            {
                Ok(()) => {}
                Err(tokio::sync::mpsc::error::TrySendError::Full(event))
                    if self
                        .pending_tty_event
                        .is_none() =>
                {
                    self.pending_tty_event = Some(event);
                }
                Err(_) => {
                    return Err(io::Error::other("failed to publish active TTY task failure"));
                }
            }
        }
        Ok(())
    }

    fn observe_data(&mut self, fact: crate::runtime::flow::DataFact) {
        let _ = self
            .resources
            .observe_data(fact);
    }

    /// Records up to `limit` queued progress facts and returns the consumed count.
    /// Empty entry ends the batch; a closed data route returns `BrokenPipe`.
    fn dispatch_data_bounded(&mut self, limit: usize) -> io::Result<usize> {
        let mut dispatched = 0;
        while dispatched < limit {
            match self
                .data_receiver
                .try_recv_entry()
            {
                TryDataEntry::Ready(fact) => {
                    self.observe_data(fact);
                    dispatched += 1;
                }
                TryDataEntry::Empty => break,
                TryDataEntry::Closed => {
                    return Err(io::Error::new(io::ErrorKind::BrokenPipe, "native data entry closed"));
                }
            }
        }
        Ok(dispatched)
    }

    /// Observes up to `limit` already completed local tasks without waiting on an empty join set.
    /// Returns the settled count or the first join-observation failure.
    fn reap_completed_bounded(&mut self, limit: usize) -> io::Result<usize> {
        let mut reaped = 0;
        while reaped < limit
            && !self
                .tasks
                .is_empty()
        {
            let Some(joined) = self
                .tasks
                .try_join_next_with_id()
            else {
                break;
            };
            self.observe_join(joined)?;
            reaped += 1;
        }
        Ok(reaped)
    }
}

/// Owns one process role's signal receivers, synchronous root and supervised I/O state.
///
/// Waiting collects progress without retaining domain borrows; the role then chooses the order
/// of synchronous, quota-limited dispatch turns and maintenance. Endpoint and peer readiness
/// queues carry identities for fused core-side I/O, not tasks or byte messages. Other transports
/// report through channels and a local `JoinSet`. Signals are dropped before the I/O state,
/// whose root owner outlives its resources; orderly async shutdown is an explicit role operation.
pub(crate) struct RoleDriver {
    // Signals and every I/O owner drop before `io` releases the role root.
    signals: SignalReceivers,
    io: IoState,
}

impl RoleDriver {
    /// Installs role signal receivers after bootstrap daemon forks, with role signals still blocked.
    /// Must run inside the role runtime; pane and job exec forks may still occur later.
    /// Returns signal-installation errors before constructing the I/O state around the owned root.
    pub(crate) fn start(core: CoreOwner) -> io::Result<Self> {
        Ok(Self {
            signals: SignalReceivers::install(&crate::process::ROLE_SIGNALS)?,
            io: IoState::new(core),
        })
    }

    /// Installs the role process and its app-owned signal callback before any process turn runs.
    pub(crate) fn install_process(&mut self, process: Process, signal_callback: SignalCallback) {
        self.io
            .process = process;
        self.io
            .signal_callback = Some(signal_callback);
    }

    /// Waits for any signal, deadline, queued work, channel input, readiness identity or task exit.
    /// An explicitly requested turn or queued owner work bypasses waiting. Polling may consume
    /// one channel item or observe one task exit, retaining owner events for later dispatch.
    /// Closed routes and join-observation failures propagate; no domain callback runs here.
    pub(crate) async fn wait_for_progress(&mut self) -> io::Result<()> {
        let Self {
            io,
            signals,
        } = self;
        if io.core_turn_requested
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
            io.core_turn_requested = false;
            return Ok(());
        }
        let has_tasks = !io
            .tasks
            .is_empty();
        poll_fn(|context| {
            let signal = signals.poll_progress(context);
            let deadline = io
                .core
                .deadlines_mut()
                .poll_ready(context);
            let pending_work = io
                .core
                .poll_pending_work(context);
            let task = if has_tasks {
                io.poll_task_completion(context)
            } else {
                Poll::Pending
            };
            let data = io.poll_data(context);
            let accepted = io.poll_accepted(context);
            let tty = io.poll_tty(context);
            let job = io.poll_job(context);
            let file = io.poll_file(context);
            let endpoint = io
                .endpoint_ready
                .poll_ready(context);
            let peer = io
                .peer_ready
                .poll_ready(context);
            let any_ready = deadline.is_ready()
                || pending_work.is_ready()
                || signal.is_ready()
                || task.is_ready()
                || data.is_ready()
                || accepted.is_ready()
                || tty.is_ready()
                || job.is_ready()
                || file.is_ready()
                || endpoint.is_ready()
                || peer.is_ready();

            for result in [signal, task, data, accepted, tty, job, file] {
                if let Poll::Ready(Err(error)) = result {
                    return Poll::Ready(Err(error));
                }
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
        } = self;
        Ok(signals.dispatch_bounded(SIGNAL_DISPATCH_QUANTUM, |signum| dispatch(io, signum)))
    }

    /// Observes a bounded batch of write-progress facts, then a bounded batch of completed tasks.
    /// Returns their respective counts; closed data entry or join-observation failures propagate.
    pub(crate) fn dispatch_io_turn(&mut self) -> io::Result<(usize, usize)> {
        let data = self
            .io
            .dispatch_data_bounded(DATA_DISPATCH_QUANTUM)?;
        let joined = self
            .io
            .reap_completed_bounded(JOIN_DISPATCH_QUANTUM)?;
        Ok((data, joined))
    }

    /// Hand each peer queued at the start of this turn to `dispatch`, with the
    /// cutoff rule of `dispatch_endpoint_turn`. A peer's service runs its
    /// owner's dispatch callbacks, which take the whole driver.
    pub(crate) fn dispatch_peer_turn(
        &mut self,
        mut dispatch: impl FnMut(&mut RoleDriver, ResourceEpoch),
    ) -> usize {
        let cutoff = self
            .io
            .peer_ready
            .len()
            .min(PEER_DISPATCH_QUANTUM);
        let mut dispatched = 0;
        while dispatched < cutoff {
            let Some(source) = self
                .io
                .peer_ready
                .pop()
            else {
                break;
            };
            dispatch(self, source);
            dispatched += 1;
        }
        dispatched
    }

    /// Transfers queued TTY events to their owner callbacks, up to the data quantum.
    /// The event retained by the wait phase is delivered before later channel entries.
    pub(crate) fn dispatch_tty_turn(
        &mut self,
        mut dispatch: impl FnMut(&mut ServerIo<'_>, TtyDriverEvent),
    ) -> usize {
        let mut dispatched = 0;
        while dispatched < DATA_DISPATCH_QUANTUM {
            let Some(event) = self
                .io
                .take_tty_event()
            else {
                break;
            };
            dispatch(
                &mut self
                    .io
                    .context(),
                event,
            );
            dispatched += 1;
        }
        dispatched
    }

    /// Processes the bounded TTY turn in its original input/ack/terminal order.
    pub(crate) fn dispatch_tty_events(&mut self) {
        let root = self
            .io
            .core
            .shared_state();
        let core = root.as_ref();
        self.dispatch_tty_turn(|_io, event| {
            ClientTtyEvents::dispatch_event(
                core.client_borrow()
                    .clients(),
                event,
                |key| Self::next_terminal_key(core, key),
                |key| {
                    core.client_borrow()
                        .output()
                        .send(key, TtyOutputCommand::Block);
                },
                |key| server_client_lost(core.server_borrow(), key),
            );
        });
    }

    /// Routes one prepared terminal key synchronously, releasing all input borrows before command dispatch.
    fn next_terminal_key(core: &CoreState, client: ClientKey) -> bool {
        let Some(step) = core
            .server_borrow()
            .with_terminal_input(client, |input| input.prepare())
        else {
            return false;
        };
        let (event, drain) = step.into_parts();
        if let Some(event) = event {
            let _ = server_client_handle_key(core.command_borrow(), client, from_terminal(event), None);
        }
        core.server_borrow()
            .with_terminal_input(client, |input| input.finish(drain));
        true
    }

    /// Transfers job output, write-progress and terminal events in channel order up to the data quantum.
    /// Callbacks run synchronously with no channel receiver borrow retained.
    pub(crate) fn dispatch_job_turn(
        &mut self,
        mut dispatch: impl FnMut(&mut ProcessIo<'_>, JobDriverEvent),
    ) -> usize {
        let mut dispatched = 0;
        while dispatched < DATA_DISPATCH_QUANTUM {
            let Some(event) = self
                .io
                .take_job_event()
            else {
                break;
            };
            dispatch(
                self.io
                    .context()
                    .process_io(),
                event,
            );
            dispatched += 1;
        }
        dispatched
    }

    /// Delivers transport events before driving a snapshot of live job IDs.
    /// Each leaf checks for owners removed by reentrant callbacks.
    pub(crate) fn dispatch_jobs(&mut self) {
        let root = self
            .io
            .core
            .shared_state();
        let core = root.as_ref();
        self.dispatch_job_turn(|io, event| crate::command::jobs::event(core.command_borrow(), io, event));
        let ids = self
            .io
            .jobs
            .ids();
        for id in ids {
            let mut io = self.io_context();
            if let Some(released) = crate::command::jobs::drive(core.command_borrow(), io.process_io(), id) {
                crate::command::jobs::release(core.command_borrow(), released);
            }
        }
    }

    /// Hand each endpoint queued at the start of this turn to `dispatch`, at
    /// most `DATA_DISPATCH_QUANTUM` of them. The cutoff is taken first: an
    /// endpoint that queues itself again while it is serviced waits for the
    /// next turn, so no endpoint is serviced twice in one turn.
    pub(crate) fn dispatch_endpoint_turn(
        &mut self,
        mut dispatch: impl FnMut(&mut IoState, ResourceEpoch),
    ) -> usize {
        let cutoff = self
            .io
            .endpoint_ready
            .len()
            .min(DATA_DISPATCH_QUANTUM);
        let mut dispatched = 0;
        while dispatched < cutoff {
            let Some(source) = self
                .io
                .endpoint_ready
                .pop()
            else {
                break;
            };
            dispatch(&mut self.io, source);
            dispatched += 1;
        }
        dispatched
    }

    /// Services ready owner endpoints before routing events that may re-enter the registry.
    pub(crate) fn dispatch_endpoints(&mut self) {
        // Step 1: freeze and consume the same readiness quantum as every endpoint turn.
        self.dispatch_endpoint_turn(Self::service_endpoint);
    }

    /// Services one readiness identity, then delivers its events outside the owner walk's borrows.
    /// A retired identity is ignored; callbacks may re-enter model storage.
    fn service_endpoint(state: &mut IoState, source: ResourceEpoch) {
        // Step 1: find and service the owner before callbacks can mutate storage.
        let core: &CoreState = &state.core;
        let mut found = None;
        visit_owned_endpoints(core, |owner, endpoint| {
            let matched = endpoint.is_source(source);
            if matched {
                found = Some((owner, endpoint.service()));
            }
            matched
        });
        // A closed endpoint queued earlier may no longer have an owner.
        let Some((owner, events)) = found else { return };
        // Step 2: preserve the endpoint's event order while routing owner effects.
        for event in events
            .into_iter()
            .flatten()
        {
            match owner {
                EndpointOwner::Pane(pane) => {
                    crate::server::window_pane_endpoint_event(core.server_borrow(), pane, source, &event);
                }
                EndpointOwner::Pipe(pane) => {
                    pipe_pane_endpoint_event(core.command_borrow(), pane, source, &event);
                }
                EndpointOwner::Control(client) => {
                    Self::dispatch_control_endpoint(state, client, source, &event);
                }
            }
        }
    }

    /// Admits each control line before reading the next, preserving parse side effects and probe order.
    fn dispatch_control_endpoint(
        state: &IoState,
        client: ClientKey,
        source: ResourceEpoch,
        event: &EndpointEvent,
    ) {
        let core: &CoreState = &state.core;
        let ControlEndpointOutcome::ReadReady =
            control::control_endpoint_event(core.control_borrow(), client, source, event)
        else {
            return;
        };
        while let Some(line) = control::next_control_line(
            core.client_borrow()
                .clients(),
            core.control_borrow()
                .store(),
            client,
            || state.resource_snapshot(),
        ) {
            CommandQueues::new(core.command_borrow()).submit_control_line(client, &line);
        }
    }

    /// Transfers file-task events in channel order up to the data quantum, including the wait-phase event.
    pub(crate) fn dispatch_file_turn(
        &mut self,
        mut dispatch: impl FnMut(&mut IoContext<'_>, FileDriverEvent),
    ) -> usize {
        let mut dispatched = 0;
        while dispatched < DATA_DISPATCH_QUANTUM {
            let Some(event) = self
                .io
                .take_file_event()
            else {
                break;
            };
            dispatch(
                self.io
                    .context()
                    .io(),
                event,
            );
            dispatched += 1;
        }
        dispatched
    }

    /// Delivers the budgeted completion prefix before transport events, retries
    /// peer pushes, then services immediate I/O and retired task completions.
    /// Each key gets a fresh I/O view so callbacks retain no driver borrow.
    pub(crate) fn dispatch_file_work(&mut self, remaining: &mut usize) {
        let root = self
            .io
            .core
            .shared_state();
        let core = root.as_ref();
        while let Some(key) = self.pop_file_done(remaining) {
            file_deliver_completion(
                core,
                self.io_context()
                    .io(),
                key,
            );
        }

        self.dispatch_file_turn(|_io, event| dispatch_file_event(core, event));

        let clients = core.client_borrow();
        file_retry_pending_pushes(clients);

        let keys = clients
            .files()
            .with_registry(|registry| {
                registry
                    .client_file_keys_all()
                    .collect::<Vec<_>>()
            });
        for key in keys {
            file_service_io(
                clients,
                self.io_context()
                    .io(),
                key,
            );
        }
    }

    /// Transfers one accepted connection, preferring the handoff retained by the wait phase.
    /// Returns `None` when no connection is queued or the receiver is closed; admission is the role's job.
    pub(crate) fn take_accepted(&mut self) -> Option<AcceptedInput> {
        self.io
            .pending_accepted_input
            .take()
            .or_else(|| {
                self.io
                    .accepted_input_receiver
                    .try_recv()
                    .ok()
            })
    }

    /// Dispatches deadlines due at one sampled instant, up to the deadline quantum.
    /// Freezes the revision cutoff before callbacks so deadlines armed during dispatch wait for another turn.
    pub(crate) fn dispatch_deadline_turn(
        &mut self,
        mut dispatch: impl FnMut(&mut ServerIo<'_>, DueDeadline),
    ) -> usize {
        let now = Instant::now();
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
    pub(crate) fn dispatch_client_deadlines(&mut self) {
        // Step 1: retain the driver's frozen revision cutoff and dispatch quantum.
        let root = self
            .io
            .core
            .shared_state();
        self.dispatch_deadline_turn(|io, due| Self::dispatch_owner_deadline(&root, io, due));
    }

    /// Routes one already-popped deadline; each leaf releases lookup borrows before effects.
    /// Native deadline owners replace upstream libevent callbacks without changing their turn position.
    fn dispatch_owner_deadline(core: &CoreState, io: &mut ServerIo<'_>, due: DueDeadline) {
        // Step 2: resolve the owner at delivery time so retired owners remain inert.
        let mux = core.mux_borrow();
        let ui = core.ui_borrow();
        let server = core.server_borrow();
        let command = core.command_borrow();
        match due.owner {
            DeadlineOwner::Tty {
                ..
            } => Self::dispatch_tty_deadline(core, due),
            DeadlineOwner::Input(_) => {
                server.with_input(None, |input| input_handle_deadline(input, due));
            }
            DeadlineOwner::Client(key) => Self::dispatch_client_deadline(core, key, due),
            DeadlineOwner::Session(_) => crate::server::session_lock::handle_deadline(server, due),
            DeadlineOwner::Window(key) => Self::dispatch_window_deadline(core, key, due),
            DeadlineOwner::Pane(key) => match due.kind {
                DeadlineKind::PaneResize => mux.with_registry(|registry| {
                    if let Some(pane) = registry.pane(key) {
                        crate::log_debug!(
                            "server_client_handle_resize_due: %{} resize timer expired",
                            pane.id()
                                .get()
                        );
                    }
                }),
                DeadlineKind::PaneSynchronizedOutput => {
                    ui.with_pane_writer(key, |writer| {
                        screen_write_handle_synchronized_output_due(writer, key, due);
                    });
                }
                DeadlineKind::PaneScrollbar => {
                    let exists = mux.with_registry(|registry| {
                        registry
                            .pane(key)
                            .is_some()
                    });
                    if exists {
                        let mut fx = crate::mux::MuxEffects::new();
                        Panes::new(mux).handle_scrollbar_due(key, due, &mut fx);
                        crate::server::mux_effects::flush(server, &mut fx);
                    }
                }
                _ => {}
            },
            DeadlineOwner::Role if due.kind == DeadlineKind::AlertsDispatch => {
                crate::server::alerts::handle_dispatch_due(server, due);
            }
            DeadlineOwner::Role if due.kind == DeadlineKind::ServerTidy => {
                server_handle_tidy_due(core);
            }
            DeadlineOwner::Role if due.kind == DeadlineKind::Redraw => {
                server_client_handle_redraw_due(due);
            }
            DeadlineOwner::RunShell(_) => {
                cmd_run_shell_handle_deadline(command, io, due);
            }
            DeadlineOwner::Monitor(_) => {
                crate::server::monitor_reports::handle_deadline(server, due);
            }
            DeadlineOwner::UiMode {
                pane: key,
                instance,
            } => {
                let mode = ui
                    .with_pane_ui(key, |ui| ui.mode_id(instance))
                    .flatten();
                let Some(mode) = mode else { return };
                match due.kind {
                    DeadlineKind::WindowClock => window_clock_handle_deadline(ui, mode, due),
                    DeadlineKind::DisplayPanes => window_panes_handle_deadline(command, mode, due),
                    DeadlineKind::CopyDrag | DeadlineKind::CopyRefresh => {
                        window_copy_handle_deadline(command, mode, due)
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// Resolves the live TTY by its resource epoch before invoking its timer callback.
    ///
    /// # Panics
    /// Every registered TTY client must carry its registry key.
    fn dispatch_tty_deadline(core: &CoreState, due: DueDeadline) {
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
            if due.kind == DeadlineKind::TtyKey {
                server.with_terminal_input(client, |input| input.set_key_expired(true));
                while Self::next_terminal_key(core, client) {}
                server.with_terminal_input(client, |input| input.set_key_expired(false));
            } else {
                crate::server::client_terminal::handle_deadline(server, client, due);
            }
        }
    }

    /// Delivers repeat/click/exit, status or format expiry only while the client still exists.
    fn dispatch_client_deadline(core: &CoreState, key: ClientKey, due: DueDeadline) {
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
            DeadlineKind::ClientKeyRepeat | DeadlineKind::ClientExit => {
                crate::server::server_client_handle_deadline(core.server_borrow(), key, due)
            }
            DeadlineKind::ClientClick => server_client_click_deadline(
                core.command_borrow(),
                core.client_borrow()
                    .clients(),
                key,
            ),
            DeadlineKind::ClientStatus | DeadlineKind::ClientMessage => {
                status_handle_deadline(core.ui_borrow(), key, due)
            }
            DeadlineKind::ClientFormatCycle => {
                crate::ui::status::format_handle_cycle_due(core.ui_borrow(), key, due)
            }
            _ => {}
        }
    }

    /// Applies a window-name timer in its lookup borrow, then routes other live-window effects outside it.
    fn dispatch_window_deadline(core: &CoreState, key: WindowKey, due: DueDeadline) {
        let exists = core
            .mux_borrow()
            .with_registry(|registry| {
                let Some(window) = registry.window(key) else {
                    return false;
                };
                if due.kind == DeadlineKind::WindowName {
                    window.handle_name_deadline(due);
                }
                true
            });
        if !exists {
            return;
        }
        match due.kind {
            DeadlineKind::WindowSilenceAlert => {
                crate::mux::alerts::Alerts::new(core.mux_borrow()).handle_silence_due(key, due)
            }
            DeadlineKind::WindowOffset => screen_write_handle_offset_due(core.server_borrow(), key, due),
            _ => {}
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
                    crate::server::client_lifecycle::free_deferred(server, key);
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
                    crate::server::window_lifecycle::reclaim_pane(server, key);
                }
            }
            DeferredFree::Session(key) => crate::server::session_lifecycle::reclaim_session(server, key),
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
            if let Some(released) = format_job_start(core.command_borrow(), request, &mut io) {
                crate::command::jobs::release(core.command_borrow(), released);
            }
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
            apply_job_request(
                &mut self
                    .io
                    .jobs,
                request,
            );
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

    /// Splits the I/O view from the peer table for synchronous endpoint operations.
    pub(crate) fn io_context_and_peers(&mut self) -> (ServerIo<'_>, &mut Peers) {
        self.io
            .context_and_peers()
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

    /// Admits one resource task, spawns it locally and records its join obligation before returning.
    /// Requires the active role `LocalSet`. Invalid, stale or already tracked resource epochs return
    /// `TrackTaskError` without spawning; the returned handle can abort but does not settle the join.
    pub(crate) fn try_spawn_io_task<F>(
        &mut self,
        metadata: TaskMetadata,
        future: F,
    ) -> std::result::Result<AbortHandle, TrackTaskError>
    where
        F: Future<Output = IoTaskExit> + 'static,
    {
        IoContext::try_spawn_io_task(
            &mut self
                .io
                .resources,
            &mut self
                .io
                .tasks,
            metadata,
            future,
        )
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
        file_shutdown_begin(
            core.client_borrow(),
            self.io
                .context()
                .io(),
        );
        job_kill_all(
            &mut self
                .io
                .jobs,
        );

        let deadline = Instant::now() + SHUTDOWN_OWNER_DEADLINE;
        loop {
            let mut format_remaining = self.format_start_turn_cutoff();
            let mut file_remaining = self.file_done_turn_cutoff();
            let mut job_remaining = self.job_request_turn_cutoff();
            self.dispatch_io_turn()?;
            self.dispatch_job_requests(&mut job_remaining);
            self.dispatch_jobs();
            self.dispatch_format_starts(&mut format_remaining);
            self.dispatch_file_work(&mut file_remaining);

            let core: &CoreState = &self
                .io
                .core;
            let model_empty = core.file_and_format_owners_empty();
            if model_empty
                && self
                    .io
                    .jobs
                    .is_empty()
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

            tokio::task::yield_now().await;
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

    /// Aborts and joins every tracked task, observing its exit and draining data facts after each join.
    /// Join-observation errors propagate; leftover metadata is an error, not proof of clean shutdown.
    ///
    /// Three records bracket the teardown. `before` and `joined` are taken
    /// here, around the joins, and are full censuses because the driver still
    /// owns everything they interrogate. The last one, `after`, is recorded by
    /// the role itself once this driver and the role process are gone: asking
    /// "did shutdown release everything" from inside the driver would
    /// photograph the role while it is still holding the answer.
    pub(crate) async fn shutdown(&mut self) -> io::Result<()> {
        crate::resource_probe::record_shutdown_phase("before", || {
            self.io
                .resource_snapshot()
        });
        self.io
            .tasks
            .abort_all();
        while !self
            .io
            .tasks
            .is_empty()
        {
            let joined = self
                .io
                .tasks
                .join_next_with_id()
                .await
                .expect("nonempty JoinSet returned no task");
            self.io
                .observe_join(joined)?;
            while self
                .io
                .dispatch_data_bounded(DATA_DISPATCH_QUANTUM)?
                != 0
            {}
        }
        if self
            .io
            .resources
            .tracked_task_count()
            != 0
        {
            return Err(io::Error::other("task metadata remained after JoinSet shutdown"));
        }
        self.io
            .core
            .release_event_cleanups();
        crate::resource_probe::record_shutdown_phase("joined", || {
            self.io
                .resource_snapshot()
        });
        Ok(())
    }

    /// Publishes output, waits without domain borrows, then services the bounded role stages.
    /// Errors propagate at their original stage; retirement safe points bracket I/O dispatch.
    pub(crate) async fn process_turn(&mut self) -> io::Result<()> {
        self.io
            .peers
            .drain_outbox();
        self.wait_for_progress()
            .await?;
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
        self.dispatch_peer_turn(|driver, source| service_peer(PeerId::new(source), driver));
        self.retire_peers();
        self.dispatch_io_turn()?;
        self.retire_peers();
        self.io
            .peers
            .drain_outbox();
        Ok(())
    }

    /// Drives `proc_loop()` maintenance after each process turn, unless exit was requested.
    /// A nonzero callback ends the loop; post-maintenance retirement and outbox drain still run.
    pub(crate) async fn run_process<F>(&mut self, mut loopcb: F) -> io::Result<()>
    where
        F: FnMut(&mut Self) -> i32,
    {
        crate::log_debug!(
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
        crate::log_debug!(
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
            .retire_peers(
                &mut self
                    .io
                    .resources,
            );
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
                let (mut io, peers) = self.io_context_and_peers();
                crate::connection::dispatch(root.command_borrow(), client, message, peers, io.process_io());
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

/// Waits for shutdown resource retirement before delivering the terminal command continuation.
pub(crate) fn file_deliver_completion(core: &CoreState, io: &mut IoContext<'_>, key: ClientFileKey) {
    if !file_shutdown_completion_ready(
        core.client_borrow()
            .files(),
        io.resources_mut(),
        key,
    ) {
        core.enqueue_file_done(key);
        return;
    }
    crate::command::file_operations::deliver_completion(core.command_borrow(), key);
}

/// Routes epoch-matched file events without postponing write-progress business effects.
pub(crate) fn dispatch_file_event(core: &CoreState, event: FileDriverEvent) {
    let source = match &event {
        FileDriverEvent::Data {
            source,
            ..
        }
        | FileDriverEvent::WriteProgress {
            source,
            ..
        }
        | FileDriverEvent::Done {
            source,
            ..
        } => *source,
    };
    let files = ClientFiles::new(core.client_borrow());
    let Some(key) = files.key_for_source(source) else {
        return;
    };
    match event {
        FileDriverEvent::Data {
            bytes,
            ..
        } => files.forward_read(key, &bytes),
        FileDriverEvent::WriteProgress {
            bytes,
            ..
        } => {
            crate::command::file_operations::deliver_write_progress(core.command_borrow(), key, bytes);
        }
        FileDriverEvent::Done {
            result,
            ..
        } => files.transport_done(key, result),
    }
}

fn peer_ended_with_output() -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, "peer ended with pending output")
}

/// One queued peer's share of a turn, in upstream `proc_event_cb` order: one
/// read and every frame it completed, then one write -- which also carries
/// what those dispatches queued -- and a bad peer whose output has drained is
/// ended.
///
/// Any dispatch may remove, kill or end this peer, so each step re-checks.
pub(crate) fn service_peer(id: PeerId, driver: &mut RoleDriver) {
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
    // Step 1: a bad peer reads nothing more.
    if !peer.is_bad() && !read_peer(id, driver) {
        return end_peer(id, driver);
    }
    driver
        .peers_mut()
        .drain_outbox();
    // Step 2: one write, then end a bad peer only after its output drains.
    match driver
        .peers_mut()
        .write_peer(id)
    {
        Ok(PeerWrite::Continue) => {}
        Ok(PeerWrite::End) | Err(_) => end_peer(id, driver),
    }
}

/// Read once, then dispatch every frame the read completed while the peer
/// still takes input. Returns `false` when the peer has to end: EOF, an I/O
/// failure or a malformed frame, each of which upstream answers with a `NULL`
/// dispatch.
pub(crate) fn read_peer(id: PeerId, driver: &mut RoleDriver) -> bool {
    use crate::tmux_transport::PeerRead;

    match driver
        .peers_mut()
        .read_peer(id)
    {
        Ok(PeerRead::NotReady) => return true,
        Ok(PeerRead::Received) => {}
        Ok(PeerRead::Eof) | Err(_) => return false,
    }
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
    crate::log_debug!("peer {id:?} message {}", header.message_type);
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
    use std::cell::Cell;
    use std::future::pending;
    use std::io::{ErrorKind, Read, Write};
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream as StdUnixStream;
    use std::process::Command;
    use std::rc::Rc;
    use std::time::Duration;

    use nix::sys::signal::{Signal, raise};
    use tokio::net::UnixStream;
    use tokio::sync::oneshot;
    use tokio::time::timeout;

    use super::*;
    use crate::control::ControlClients;
    use crate::runtime::TaskFailure;
    use crate::runtime::flow::data_entry;
    use crate::runtime::flow::{ResourceFlowProducer, TerminalCause};
    use crate::runtime::test_support::pending_endpoint;
    use crate::runtime::{
        IoTaskKind, QuiesceIntent, QuiesceOutcome, ResourceFault, ResourceLifecycle, ResourceOperationError,
        UnregisteredResource,
    };

    const SIGNAL_CHILD_ENV: &str = "SOMA_WP3B_ROLE_SIGNAL_CHILD";
    const SIGNAL_CHILD_TEST: &str = "app::driver::tests::role_driver_signal_child";
    const SUPERVISION_CHILD_ENV: &str = "SOMA_WP3C_SUPERVISION_CHILD";
    const SUPERVISION_CHILD_TEST: &str = "app::driver::tests::role_driver_supervision_child";

    /// Losing a job client during synchronous formatting keeps storage until the driver's safe point.
    #[test]
    fn format_tree_does_not_change_lost_client_deferred_reclamation() {
        use crate::app::test_support::connect_client;
        use crate::format::{FormatFlags, FormatTag, FormatTree};

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = crate::app::core::test_support::test_core();
        let core = owner.shared_state();
        crate::command::test_support::initialize_options(&core);
        let mut driver = RoleDriver::start(owner).unwrap();
        driver.install_process(
            Process::start(
                b"",
                b"format-client-loss",
                nix::sys::signal::SigSet::empty(),
                soma_tmux_ipc::PROTOCOL_VERSION,
            ),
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
        use crate::kernel::client_flags::ClientFlags;
        use crate::kernel::model_key::ClientKey;
        use std::io::{self, Read, Write};
        use std::os::unix::net::UnixStream as StdUnixStream;
        use std::sync::Arc;
        use std::time::Duration;

        use bstr::BString;
        use nix::sys::signal::SigSet;
        use tokio::net::UnixStream;
        use tokio::time::timeout;

        use crate::app::core::CoreState;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::client::{Client, ClientView};
        use crate::process::Process;
        use crate::runtime::ResourceLifecycle;
        use crate::runtime::identity::ResourceId;
        #[cfg(soma_internal_resource_probe)]
        use crate::runtime::test_support::live_counts;
        use crate::runtime::test_support::run_isolated_child;
        use crate::server::client_lifecycle::create as create_client;
        use crate::tmux_transport::test_support::send_raw;
        use crate::tmux_transport::{AcceptedConnection, PeerId, PeerSender, Peers};
        use soma_tmux_ipc::{MessageType, PROTOCOL_VERSION, WIRE_HEADER_LEN, message};

        const CHILD_ENV: &str = "SOMA_FUSED_PEER_CHILD";
        const CHILD_TEST: &str = "app::driver::tests::fused_peers::fused_peer_child";

        /// Every role installs a signal callback; these turns deliver no signals.
        fn ignore_signal(_: &crate::app::core::CoreState, _: i32, _: &mut crate::app::driver::IoState) {}

        /// Given a local socket, when accepted, then its immutable credentials match the sender.
        fn credentials_are_captured_at_accept(driver: &mut RoleDriver) {
            // Given
            let (stream, _other) = StdUnixStream::pair().expect("credential socket pair");
            stream
                .set_nonblocking(true)
                .expect("nonblocking credential socket");
            let stream = UnixStream::from_std(stream).expect("register credential socket");
            // When
            let (mut io, peers) = driver.io_context_and_peers();
            let peer = peers.add_peer(
                AcceptedConnection::new(stream),
                io.io()
                    .resources_mut(),
            );
            // Then
            assert_eq!(
                driver
                    .peers_mut()
                    .peer(peer.id())
                    .expect("accepted peer")
                    .credential_ids(),
                (rustix::process::getuid().as_raw(), rustix::process::getgid().as_raw())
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
            wire(u32::from(message_type), std::process::id(), payload)
        }

        /// A production server client retained so its state remains observable after peer loss.
        fn add_peer(core: &CoreState, driver: &mut RoleDriver) -> (PeerSender, ClientKey, StdUnixStream) {
            let (stream, other) = StdUnixStream::pair().expect("failed to create a socket pair");
            stream
                .set_nonblocking(true)
                .expect("failed to make the peer stream nonblocking");
            let stream = UnixStream::from_std(stream).expect("failed to register the peer stream");
            #[cfg(soma_internal_resource_probe)]
            let leases = live_counts().leases;
            let (mut io, peers) = driver.io_context_and_peers();
            let key =
                create_client(core.server_borrow(), AcceptedConnection::new(stream), peers, io.process_io());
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
            let peer = client
                .read(Client::peer_sender)
                .expect("new client has no peer sender");
            let mut io = driver.io_context();
            assert_eq!(
                io.io()
                    .resources()
                    .tracked_task_count(),
                0
            );
            #[cfg(soma_internal_resource_probe)]
            assert_eq!(live_counts().leases, leases, "a fused peer holds a lease");
            other
                .set_read_timeout(Some(Duration::from_secs(5)))
                .expect("failed to bound reads of the other end");
            (peer, key, other)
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

        fn closed(driver: &mut RoleDriver, resource: ResourceId) -> bool {
            let mut io = driver.io_context();
            matches!(
                io.io()
                    .resources()
                    .lifecycle(resource),
                Ok(ResourceLifecycle::Closed)
            )
        }

        /// Remove `peer` as its owner does outside a dispatch. The removal asks
        /// for a turn of its own, and that turn closes the socket root.
        async fn remove(driver: &mut RoleDriver, peer_id: PeerId) -> io::Result<()> {
            let resource = driver
                .peers_mut()
                .peer(peer_id)
                .expect("test peer disappeared before removal")
                .resource();
            driver
                .peers_mut()
                .remove_peer(peer_id);
            assert!(
                driver
                    .peers_mut()
                    .peer(peer_id)
                    .is_none()
            );
            turn_until(driver, |driver| closed(driver, resource)).await
        }

        /// Given queued identify frames, when serviced, then every capability arrives in wire order before EOF.
        async fn data_is_dispatched_before_the_end_of_the_peer(
            core: &CoreState,
            driver: &mut RoleDriver,
        ) -> io::Result<()> {
            // Given
            let (peer, key, mut other) = add_peer(core, driver);
            let client = ClientView::new(core.client_borrow(), key);
            let resource = driver
                .peers_mut()
                .peer(peer.id())
                .unwrap()
                .resource();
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

            turn_until(driver, |driver| closed(driver, resource)).await?;
            client.read(|client| {
                assert_eq!(
                    client
                        .pid()
                        .as_raw(),
                    317,
                    "EOF overtook a buffered identify frame"
                );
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
                peer.send(&message::Ready.encode(), None)
                    .is_err(),
                "an ended peer took output"
            );
            assert!(
                driver
                    .peers_mut()
                    .peer(peer.id())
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
            let resource = driver
                .peers_mut()
                .peer(peer.id())
                .expect("test peer disappeared during dispatch")
                .resource();
            other.write_all(
                &[
                    wire(u32::from(MessageType::MSG_IDENTIFY_CLIENTPID), 0, b""),
                    wire(u32::from(MessageType::MSG_IDENTIFY_CLIENTPID), 0, &111_i32.to_ne_bytes()),
                    wire(u32::from(MessageType::MSG_IDENTIFY_CLIENTPID), 0, &222_i32.to_ne_bytes()),
                ]
                .concat(),
            )?;

            // When / Then
            turn_until(driver, |driver| closed(driver, resource)).await?;
            client.read(|client| {
                assert_eq!(
                    client
                        .pid()
                        .as_raw(),
                    0,
                    "dispatch continued after the invalid frame"
                );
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
            assert!(closed(driver, resource));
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
            let resource = driver
                .peers_mut()
                .peer(peer.id())
                .unwrap()
                .resource();
            assert!(send_raw(&peer, MessageType::MSG_EXIT, b"bye").is_ok());
            driver
                .peers_mut()
                .kill_peer(peer.id());
            assert!(send_raw(&peer, MessageType::MSG_EXIT, b"late").is_err(), "a bad peer took output");
            other.write_all(&wire(u32::from(MessageType::MSG_IDENTIFY_CLIENTPID), 0, &111_i32.to_ne_bytes()))?;

            turn_until(driver, |driver| closed(driver, resource)).await?;
            client.read(|client| {
                assert_eq!(
                    client
                        .pid()
                        .as_raw(),
                    0,
                    "a killed peer dispatched input"
                );
                assert!(
                    client
                        .flags()
                        .contains(ClientFlags::DEAD),
                    "the drained peer did not end its client"
                );
            });
            let mut received = vec![0; WIRE_HEADER_LEN + 3];
            other.read_exact(&mut received)?;
            assert_eq!(received, sent(MessageType::MSG_EXIT, b"bye"));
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
                assert!(send_raw(&peer, MessageType::MSG_LOCK, payload).is_ok());
            }
            timeout(Duration::from_secs(5), driver.shutdown_peers())
                .await
                .expect("shutdown did not finish")?;

            let mut received = Vec::new();
            other.read_to_end(&mut received)?;
            assert_eq!(
                received,
                [sent(MessageType::MSG_LOCK, b"one"), sent(MessageType::MSG_LOCK, b"two")].concat()
            );

            other.write_all(&wire(u32::from(MessageType::MSG_IDENTIFY_CLIENTPID), 0, &111_i32.to_ne_bytes()))?;
            for _ in 0..4 {
                match timeout(Duration::from_millis(50), driver.process_turn()).await {
                    Ok(turn) => turn?,
                    Err(_) => break,
                }
            }
            client.read(|client| {
                assert_eq!(
                    client
                        .pid()
                        .as_raw(),
                    0,
                    "a cancelled peer dispatched input"
                );
                assert!(
                    !client
                        .flags()
                        .contains(ClientFlags::DEAD),
                    "shutdown reported peer end"
                );
                assert_eq!(client.peer_id(), Some(peer.id()), "shutdown detached the client's peer");
            });
            remove(driver, peer.id()).await?;
            crate::server::server_client_lost(core.server_borrow(), key);
            client.release();
            Ok(())
        }

        #[test]
        fn fused_peers_dispatch_end_and_shut_down_in_a_fresh_sandbox() {
            run_isolated_child(CHILD_ENV, CHILD_TEST);
        }

        #[test]
        fn fused_peer_child() -> io::Result<()> {
            if std::env::var_os(CHILD_ENV).is_none() {
                return Ok(());
            }

            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let definition = crate::config::options::OptionDef::find(b"extended-keys").unwrap();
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
                *driver.peers_mut() = Peers::new(Arc::default());
                #[cfg(soma_internal_resource_probe)]
                {
                    let counts = live_counts();
                    assert_eq!(
                        [counts.roots, counts.leases, counts.descriptors, counts.registrations],
                        [baseline.roots, baseline.leases, baseline.descriptors, baseline.registrations],
                        "a fused peer kept a root, lease, descriptor or registration"
                    );
                }
                driver
                    .shutdown()
                    .await
            })?
        }
    }

    mod peer_contracts {
        use std::io::IoSlice;
        use std::mem::MaybeUninit;
        use std::os::fd::AsFd;

        use rustix::net::{SendAncillaryBuffer, SendAncillaryMessage, SendFlags, sendmsg};

        use super::*;
        use crate::client::file::{ClientFileEvent, FileAdmission};
        use crate::client::{Client, ClientSendFailed, ClientView};
        use crate::command::file_operations::probe::{self, FileProbe};
        use crate::kernel::client_flags::ClientFlags;
        use crate::server::client_lifecycle::create as create_client;
        use crate::tmux_transport::AcceptedConnection;
        use soma_tmux_ipc::{IMSG_FD_MARK, MessageType, PROTOCOL_VERSION, WIRE_HEADER_LEN, message};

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
            match rustix::net::send(remote, b"\0", SendFlags::NOSIGNAL) {
                Ok(_) => true,
                Err(rustix::io::Errno::PIPE) => false,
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
                    Process::start(b"", b"peer-contract", nix::sys::signal::SigSet::empty(), PROTOCOL_VERSION),
                    |_, _, _| {},
                );
                let (stream, remote) = StdUnixStream::pair().unwrap();
                remote
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let stream = tokio_stream(stream);
                stream
                    .writable()
                    .await
                    .unwrap();
                let (mut io, peers) = driver.io_context_and_peers();
                let client =
                    create_client(core.server_borrow(), AcceptedConnection::new(stream), peers, io.process_io());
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
            fn queue_frame(
                &self,
                message_type: MessageType,
                payload: &[u8],
            ) -> std::result::Result<(), ClientSendFailed> {
                let peer = ClientView::new(
                    self.core
                        .client_borrow(),
                    self.client,
                )
                .read(Client::peer_sender)
                .ok_or(ClientSendFailed)?;
                crate::tmux_transport::test_support::send_raw(&peer, message_type, payload)
                    .map_err(|_| ClientSendFailed)
            }

            async fn send(&mut self, bytes: &[u8], descriptor: Option<OwnedFd>) {
                // Arm the fused link's own read waker before sending; do not borrow its socket twice.
                self.driver
                    .dispatch_peer_turn(|driver, source| service_peer(PeerId::new(source), driver));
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
                timeout(
                    Duration::from_secs(2),
                    self.driver
                        .wait_for_progress(),
                )
                .await
                .unwrap()
                .unwrap();
            }

            /// Opens the ordinary remote stdin protocol and reads its actual allocated stream number.
            async fn open_read(&mut self, callback: FileProbe) -> i32 {
                let admission = ClientFiles::new(
                    self.core
                        .client_borrow(),
                )
                .read(Some(self.client), b"-", true);
                let FileAdmission::Admitted {
                    file,
                    cancellable,
                } = admission
                else {
                    panic!("remote stdin was refused")
                };
                assert!(cancellable);
                probe::register(
                    self.core
                        .command_borrow(),
                    file,
                    callback,
                );
                self.driver
                    .flush_peer(self.peer)
                    .await
                    .unwrap();
                let mut header = [0; WIRE_HEADER_LEN];
                self.remote
                    .read_exact(&mut header)
                    .unwrap();
                assert_eq!(
                    u32::from_ne_bytes(
                        header[..4]
                            .try_into()
                            .unwrap()
                    ),
                    u32::from(MessageType::MSG_READ_OPEN)
                );
                let length = u32::from_ne_bytes(
                    header[4..8]
                        .try_into()
                        .unwrap(),
                ) as usize;
                let mut payload = vec![0; length - WIRE_HEADER_LEN];
                self.remote
                    .read_exact(&mut payload)
                    .unwrap();
                i32::from_ne_bytes(
                    payload[..4]
                        .try_into()
                        .unwrap(),
                )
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
                for _ in 0..2 {
                    service_peer(self.peer, self.driver);
                    assert_eq!(clients.with_clients(|clients| clients.client_pins(self.client)), pins);
                    assert!(
                        self.driver
                            .peers_mut()
                            .peer(self.peer)
                            .is_none()
                    );
                }
                assert!(
                    self.queue_frame(MessageType::MSG_IDENTIFY_DONE, &[])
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
                let mut remaining = self
                    .driver
                    .file_done_turn_cutoff();
                self.driver
                    .dispatch_file_work(&mut remaining);
                view.release();
                self.driver
                    .dispatch_deferred_frees();
            }
        }

        fn start_driver() -> RoleDriver {
            let owner = crate::app::core::test_support::test_core();
            let definition = crate::config::options::OptionDef::find(b"extended-keys").unwrap();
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
            assert_eq!(signum, Signal::SIGUSR1 as i32);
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

        fn read_frame(stream: i32, bytes: &[u8]) -> Vec<u8> {
            frame(
                MessageType::MSG_READ,
                PROTOCOL_VERSION,
                &[
                    stream
                        .to_ne_bytes()
                        .as_slice(),
                    bytes,
                ]
                .concat(),
                false,
            )
        }

        fn sent(kind: MessageType, payload: &[u8]) -> Vec<u8> {
            let mut bytes = frame(kind, PROTOCOL_VERSION, payload, false);
            bytes[12..16].copy_from_slice(&std::process::id().to_ne_bytes());
            bytes
        }

        fn run_case<F: Future<Output = ()>>(name: &str, check: impl FnOnce() -> F) {
            const ENV: &str = "SOMA_DRIVER_PEER_CONTRACT_CHILD";
            if std::env::var_os(ENV).is_none() {
                run_isolated_child(ENV, &format!("app::driver::tests::peer_contracts::{name}"));
                return;
            }
            eprintln!("TRACE peer contract: {name}");
            run_role(check).unwrap();
        }

        #[test]
        fn each_frame_commits_and_releases_its_descriptor_before_the_next_frame() {
            run_case("each_frame_commits_and_releases_its_descriptor_before_the_next_frame", || async {
                let mut driver = start_driver();
                for keep in [false, true] {
                    let mut fixture = ConnectedClient::new(&mut driver).await;
                    let (descriptor, mut probe) = StdUnixStream::pair().unwrap();
                    probe
                        .set_read_timeout(Some(Duration::from_secs(2)))
                        .unwrap();
                    let calls = Rc::new(Cell::new(0));
                    let observed = calls.clone();
                    let client = fixture.client;
                    // MSG_READ is a real synchronous file delivery, after the identify frame in the same read.
                    let stream = fixture
                        .open_read(Box::new(move |core, key, event| {
                            let ClientFileEvent::Data {
                                bytes,
                            } = event
                            else {
                                return 0;
                            };
                            assert_eq!(key, Some(client));
                            let view = ClientView::new(core.clients(), client);
                            match observed.get() {
                                0 => {
                                    assert_eq!(bytes, b"second");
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
                                        assert_eq!(
                                            view.read(|client| client
                                                .pid()
                                                .as_raw()),
                                            317,
                                            "previous frame did not commit"
                                        );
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
                                    assert_eq!(bytes, b"third");
                                    assert_eq!(
                                        probe
                                            .read(&mut [0])
                                            .unwrap(),
                                        0,
                                        "consumer did not release its FD"
                                    );
                                }
                                _ => panic!("unexpected extra file delivery"),
                            }
                            observed.set(observed.get() + 1);
                            bytes.len()
                        }))
                        .await;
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
                    fixture
                        .send(
                            &[first, read_frame(stream, b"second"), read_frame(stream, b"third")].concat(),
                            Some(descriptor.into()),
                        )
                        .await;
                    assert!(read_peer(fixture.peer, fixture.driver));
                    assert_eq!(calls.get(), 2, "one read did not synchronously dispatch every frame");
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
                driver
                    .shutdown()
                    .await
                    .unwrap();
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
                fixture
                    .send(&bytes, Some(descriptor.into()))
                    .await;
                for _ in 0..32 {
                    fixture
                        .queue_frame(MessageType::MSG_IDENTIFY_DONE, &[])
                        .unwrap();
                }
                service_peer(fixture.peer, fixture.driver);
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
                    .read(|client| client
                        .pid()
                        .as_raw()),
                    0
                );
                assert!(
                    fixture
                        .queue_frame(MessageType::MSG_IDENTIFY_DONE, &[])
                        .is_err()
                );
                assert_eq!(
                    probe
                        .read(&mut [0])
                        .unwrap(),
                    0
                );

                service_peer(fixture.peer, fixture.driver);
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
                driver
                    .shutdown()
                    .await
                    .unwrap();
            });
        }

        #[test]
        fn callback_removal_stops_the_same_read_and_retires_after_return() {
            run_case("callback_removal_stops_the_same_read_and_retires_after_return", || async {
                let mut driver = start_driver();
                let mut fixture = ConnectedClient::new(&mut driver).await;
                let called = Rc::new(Cell::new(0));
                let observed = called.clone();
                let mut probe = fixture
                    .remote
                    .try_clone()
                    .unwrap();
                probe
                    .set_nonblocking(true)
                    .unwrap();
                let stream = fixture
                    .open_read(Box::new(move |core, key, event| {
                        let ClientFileEvent::Data {
                            bytes,
                        } = event
                        else {
                            return 0;
                        };
                        assert_eq!(bytes, b"remove");
                        let view = ClientView::new(core.clients(), key.unwrap());
                        assert!(
                            view.read(Client::flags)
                                .contains(ClientFlags::READ_ONLY),
                            "peer dispatch overtook the signal stage"
                        );
                        server_client_lost(core.server(), key.unwrap());
                        assert_eq!(view.read(Client::peer_id), None);
                        assert!(
                            view.send(&message::IdentifyDone.encode())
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
                        observed.set(observed.get() + 1);
                        bytes.len()
                    }))
                    .await;
                fixture
                    .send(
                        &[
                            read_frame(stream, b"remove"),
                            frame(
                                MessageType::MSG_IDENTIFY_CLIENTPID,
                                PROTOCOL_VERSION,
                                &111_i32.to_ne_bytes(),
                                false,
                            ),
                        ]
                        .concat(),
                        None,
                    )
                    .await;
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
                // One real turn delivers the signal, removes the owner, retires, then reaches I/O.
                fixture
                    .driver
                    .io
                    .signal_callback = Some(mark_signal);
                raise(Signal::SIGUSR1).unwrap();
                // Collect the delivered count before the requested turn bypasses polling.
                fixture
                    .driver
                    .wait_for_progress()
                    .await
                    .unwrap();
                let (sender, receiver) = data_entry();
                drop(sender);
                fixture
                    .driver
                    .io
                    .data_receiver = receiver;
                fixture
                    .driver
                    .io
                    .core_turn_requested = true;
                let error = fixture
                    .driver
                    .process_turn()
                    .await
                    .unwrap_err();
                assert_eq!(error.to_string(), "native data entry closed");
                assert_eq!(called.get(), 1);
                assert_eq!(
                    ClientView::new(
                        fixture
                            .core
                            .client_borrow(),
                        fixture.client
                    )
                    .read(|client| client
                        .pid()
                        .as_raw()),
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
                // Restore a live route for the fixture's ordinary owner shutdown.
                let (sender, receiver) = data_entry();
                fixture
                    .driver
                    .io
                    .data_sender = sender;
                fixture
                    .driver
                    .io
                    .data_receiver = receiver;
                fixture
                    .finish()
                    .await;
                driver
                    .shutdown()
                    .await
                    .unwrap();
            });
        }

        #[test]
        fn flush_shutdown_and_turn_errors_keep_their_distinct_contracts() {
            run_case("flush_shutdown_and_turn_errors_keep_their_distinct_contracts", || async {
                let mut driver = start_driver();
                let mut fixture = ConnectedClient::new(&mut driver).await;
                fixture
                    .queue_frame(MessageType::MSG_IDENTIFY_DONE, b"ordinary")
                    .unwrap();
                fixture
                    .driver
                    .flush_peer(fixture.peer)
                    .await
                    .unwrap();
                let mut ordinary = vec![0; WIRE_HEADER_LEN + b"ordinary".len()];
                fixture
                    .remote
                    .read_exact(&mut ordinary)
                    .unwrap();
                assert_eq!(ordinary, sent(MessageType::MSG_IDENTIFY_DONE, b"ordinary"));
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
                    .queue_frame(MessageType::MSG_IDENTIFY_DONE, b"queued")
                    .unwrap();
                fixture
                    .driver
                    .process_mut()
                    .request_exit();
                fixture
                    .driver
                    .io
                    .core_turn_requested = true;
                fixture
                    .driver
                    .flush_peer(fixture.peer)
                    .await
                    .unwrap();
                assert!(
                    fixture
                        .driver
                        .io
                        .core_turn_requested,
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
                assert_eq!(received, sent(MessageType::MSG_IDENTIFY_DONE, b"queued"));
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
                        .queue_frame(MessageType::MSG_IDENTIFY_DONE, b"pending")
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

                for fail_in_io in [false, true] {
                    let fixture = ConnectedClient::new(&mut driver).await;
                    fixture
                        .queue_frame(MessageType::MSG_IDENTIFY_DONE, b"pending")
                        .unwrap();
                    fixture
                        .driver
                        .io
                        .signal_callback = Some(mark_signal);
                    raise(Signal::SIGUSR1).unwrap();
                    fixture
                        .driver
                        .wait_for_progress()
                        .await
                        .unwrap();
                    let (sender, receiver) = data_entry();
                    drop(sender);
                    fixture
                        .driver
                        .io
                        .data_receiver = receiver;
                    fixture
                        .driver
                        .io
                        .core_turn_requested = fail_in_io;
                    let error = fixture
                        .driver
                        .flush_peer(fixture.peer)
                        .await
                        .unwrap_err();
                    assert_eq!(error.kind(), ErrorKind::BrokenPipe);
                    assert_eq!(error.to_string(), "native data entry closed");
                    assert_eq!(
                        ClientView::new(
                            fixture
                                .core
                                .client_borrow(),
                            fixture.client
                        )
                        .read(Client::flags)
                        .contains(ClientFlags::READ_ONLY),
                        fail_in_io,
                        "signal service crossed the wait failure or failed to precede I/O"
                    );
                    assert_eq!(
                        fixture
                            .driver
                            .peers_mut()
                            .peer(fixture.peer)
                            .unwrap()
                            .has_pending_output(),
                        !fail_in_io,
                        "peer service crossed the wait failure or failed to precede I/O"
                    );
                    fixture.assert_live();
                    fixture
                        .driver
                        .dispatch_signal_turn(|_, _| {})
                        .unwrap();
                    let (sender, receiver) = data_entry();
                    fixture
                        .driver
                        .io
                        .data_sender = sender;
                    fixture
                        .driver
                        .io
                        .data_receiver = receiver;
                    fixture
                        .finish()
                        .await;
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            });
        }

        #[test]
        fn malformed_read_and_write_errors_notify_once() {
            run_case("malformed_read_and_write_errors_notify_once", || async {
                let mut driver = start_driver();
                for malformed in [true, false] {
                    let mut fixture = ConnectedClient::new(&mut driver).await;
                    if malformed {
                        let mut bytes = frame(MessageType::MSG_IDENTIFY_DONE, PROTOCOL_VERSION, &[], false);
                        bytes[4..8].copy_from_slice(&1_u32.to_ne_bytes());
                        fixture
                            .send(&bytes, None)
                            .await;
                    } else {
                        rustix::net::shutdown(&fixture.remote, rustix::net::Shutdown::Read).unwrap();
                        fixture
                            .queue_frame(MessageType::MSG_IDENTIFY_DONE, b"write-error")
                            .unwrap();
                    }
                    service_peer(fixture.peer, fixture.driver);
                    fixture.assert_ended_once();
                    assert!(server_end_open(&fixture.remote), "retired inside the dispatch");
                    fixture
                        .finish()
                        .await;
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            });
        }
    }

    #[cfg(soma_internal_resource_probe)]
    mod tty_census {
        use super::IoState;
        use crate::app::core::test_support::test_core;
        use crate::client::test_support::register_test_client;

        /// Given no active clients, when a detached client retains input, then its terminal still reports.
        #[test]
        fn empty_and_detached_clients_keep_tty_coverage_complete() {
            // Given
            let state = IoState::new(test_core());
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
            let removed = clients.with_clients_mut(|clients| {
                assert_eq!(clients.unpin_client(key), Ok(0));
                clients.remove_client(key)
            });
            drop(removed.expect("detached unpinned client is removed"));
            assert_eq!(state.resource_snapshot(), baseline);
        }
    }

    fn tokio_stream(stream: StdUnixStream) -> UnixStream {
        stream
            .set_nonblocking(true)
            .expect("failed to make test stream nonblocking");
        UnixStream::from_std(stream).expect("failed to create Tokio test stream")
    }

    fn task_exit(source: ResourceEpoch) -> IoTaskExit {
        let producer = ResourceFlowProducer::new(source, data_entry().0);
        IoTaskExit::new(source, producer.write_fence(TerminalCause::Drained))
    }

    fn run_isolated_child(environment: &str, test: &str) {
        let root = crate::test_support::repo_root();
        let executable = std::env::current_exe().expect("missing unit-test executable");
        let status = Command::new("/usr/bin/timeout")
            .args([
                "--signal=TERM",
                "--kill-after=2s",
                "10s",
                "/usr/bin/bwrap",
                "--unshare-all",
                "--die-with-parent",
                "--new-session",
                "--ro-bind",
                "/",
                "/",
                "--tmpfs",
                "/tmp",
                "--proc",
                "/proc",
                "--dev",
                "/dev",
                "--clearenv",
                "--setenv",
                "PATH",
                "/bin:/usr/bin",
                "--setenv",
                environment,
                "1",
                "--chdir",
            ])
            .arg(root)
            .arg(executable)
            .args(["--exact", test, "--nocapture", "--test-threads=1"])
            .status()
            .expect("failed to launch isolated driver child");
        assert!(status.success(), "isolated driver child failed: {status}");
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

    #[test]
    fn io_context_borrows_facilities_owned_by_io_state() {
        let mut io = IoState::new(crate::app::core::test_support::test_core());
        {
            let mut context = io.context();
            let context = context.io();
            assert_eq!(
                context
                    .resources()
                    .tracked_task_count(),
                0
            );
            assert_eq!(
                context
                    .resources_mut()
                    .tracked_task_count(),
                0
            );
        }

        let mut context = io.context();
        let context = context.io();
        assert_eq!(
            context
                .resources()
                .tracked_task_count(),
            0
        );
    }

    /// Lock orchestration without adding observer callbacks to the production turn.
    #[test]
    fn role_turn_stage_order_is_frozen() {
        fn assert_stages(source: &str, start: &str, end: &str, expected: &[&str]) {
            let body = source
                .split_once(start)
                .unwrap()
                .1
                .split_once(end)
                .unwrap()
                .0;
            let mut trace = Vec::new();
            for &stage in expected {
                if trace
                    .iter()
                    .any(|(_, seen)| *seen == stage)
                {
                    continue;
                }
                trace.extend(
                    body.match_indices(stage)
                        .map(|(offset, _)| (offset, stage)),
                );
            }
            trace.sort_by_key(|(offset, _)| *offset);
            assert_eq!(
                trace
                    .into_iter()
                    .map(|(_, stage)| stage)
                    .collect::<Vec<_>>(),
                expected
            );
        }

        assert_stages(
            include_str!("driver.rs"),
            "pub(crate) async fn process_turn(",
            "/// Drives `proc_loop()`",
            &[
                ".drain_outbox()",
                ".wait_for_progress()",
                ".dispatch_signal_turn(",
                ".dispatch_peer_turn(",
                ".retire_peers()",
                ".dispatch_io_turn()",
                ".retire_peers()",
                ".drain_outbox()",
            ],
        );
        assert_stages(
            include_str!("driver.rs"),
            "pub(crate) async fn run_process<F>",
            "/// Drives turns until",
            &[".process_turn()", "loopcb(self)", ".retire_peers()", ".drain_outbox()"],
        );
        assert_stages(
            include_str!("role/server.rs"),
            "fn server_loop(",
            "/// Handles a standard signal",
            &[
                ".format_start_turn_cutoff()",
                ".file_done_turn_cutoff()",
                ".job_request_turn_cutoff()",
                ".dispatch_deferred_frees()",
                "Timestamp::now()",
                ".dispatch_tty_events()",
                ".dispatch_job_requests(",
                ".dispatch_jobs();",
                ".dispatch_endpoints()",
                "pane_lifecycle::dispatch_lifecycle(",
                ".dispatch_format_starts(",
                ".dispatch_file_work(",
                "cmdq_next(core.command_borrow(), None",
                "cmdq_next(core.command_borrow(), Some",
                ".dispatch_client_deadlines()",
                "server_client_loop(core.server_borrow(), &mut driver.io_context())",
                "pane_lifecycle::dispatch_lifecycle(",
                "control_lifecycle_dispatch(",
                ".dispatch();",
                ".request_core_turn()",
                "let exit_empty",
            ],
        );
    }

    #[test]
    fn endpoint_walk_keeps_per_pane_slots_then_shared_control_and_stops_early() {
        use crate::client::test_support::register_test_client_with_flags;
        use crate::kernel::client_flags::ClientFlags;
        use crate::kernel::geometry::Size;
        use crate::runtime::witness::Descriptor;

        let state = IoState::new(crate::app::core::test_support::test_core());
        let core = &state.core;
        let size = Size {
            width: 80,
            height: 24,
        };
        let panes = [crate::mux::test_support::pane(core, size), crate::mux::test_support::pane(core, size)];
        let mut peers = Vec::new();
        core.mux_borrow()
            .with_registry_and_pane_process_mut(|_, processes| {
                for key in panes {
                    let io = processes
                        .get_mut(key)
                        .unwrap()
                        .io_mut();
                    let (pty, peer) = StdUnixStream::pair().unwrap();
                    peers.push(peer);
                    io.install_endpoint(*pending_endpoint(pty.into(), false, false));
                    let (pipe, peer) = StdUnixStream::pair().unwrap();
                    peers.push(peer);
                    io.start_pipe(*pending_endpoint(pipe.into(), false, false));
                }
            });
        let client = register_test_client_with_flags(
            core,
            b"shared-control-walk",
            ClientFlags::CONTROL | ClientFlags::CONTROL_CONTROL,
        );
        let (stdin, peer) = StdUnixStream::pair().unwrap();
        peers.push(peer);
        core.client_borrow()
            .with_clients_mut(|clients| {
                clients
                    .client_mut(client)
                    .unwrap()
                    .identified()
                    .replace_stdin(Some(Descriptor::owned(stdin.into())));
            });
        ControlClients::new(core.control_borrow())
            .context(client)
            .start();
        let expected = [
            EndpointOwner::Pane(panes[0]),
            EndpointOwner::Pipe(panes[0]),
            EndpointOwner::Pane(panes[1]),
            EndpointOwner::Pipe(panes[1]),
            EndpointOwner::Control(client),
        ];
        let mut trace = Vec::new();
        visit_owned_endpoints(core, |owner, _| {
            trace.push(owner);
            false
        });
        assert_eq!(trace, expected, "shared -CC endpoint must be visited once");
        for stop in 0..expected.len() {
            trace.clear();
            visit_owned_endpoints(core, |owner, _| {
                trace.push(owner);
                owner == expected[stop]
            });
            assert_eq!(trace, expected[..=stop]);
        }
    }

    #[test]
    fn peer_quota_leaves_backlog_while_endpoint_work_still_runs() {
        run_role(|| async {
            let mut driver = RoleDriver::start(crate::app::core::test_support::test_core()).unwrap();
            let mut endpoints = Vec::new();
            let mut peers = Vec::new();
            let mut sources = Vec::new();
            for _ in 0..PEER_DISPATCH_QUANTUM + 2 {
                let (stream, peer) = StdUnixStream::pair().unwrap();
                peers.push(peer);
                let mut endpoint = pending_endpoint(stream.into(), true, true);
                let mut io = driver.io_context();
                let (resources, ready) = io
                    .io()
                    .resources_and_endpoint_ready();
                endpoint.open(resources, ready);
                let source = endpoint
                    .source()
                    .unwrap();
                driver
                    .io
                    .peer_ready
                    .waker(source)
                    .wake_by_ref();
                sources.push(source);
                endpoints.push(endpoint);
            }
            let queue = Arc::clone(
                &driver
                    .io
                    .peer_ready,
            );
            let mut trace = Vec::new();
            assert_eq!(
                driver.dispatch_peer_turn(|_, source| {
                    trace.push(source);
                    queue
                        .waker(source)
                        .wake_by_ref();
                }),
                PEER_DISPATCH_QUANTUM
            );
            assert_eq!(trace, sources[..PEER_DISPATCH_QUANTUM]);
            assert_eq!(queue.len(), sources.len(), "requeued peers belong to the next turn");
            let mut endpoint_trace = Vec::new();
            assert!(driver.dispatch_endpoint_turn(|_, source| endpoint_trace.push(source)) > 0);
            assert_eq!(endpoint_trace[0], sources[0], "peer backlog starved endpoint work");
            trace.clear();
            assert_eq!(driver.dispatch_peer_turn(|_, source| trace.push(source)), PEER_DISPATCH_QUANTUM);
            let expected: Vec<_> = sources[PEER_DISPATCH_QUANTUM..]
                .iter()
                .chain(&sources[..PEER_DISPATCH_QUANTUM - 2])
                .copied()
                .collect();
            assert_eq!(trace, expected, "backlog must precede callback requeues");
            for endpoint in &mut endpoints {
                crate::runtime::NativeEndpoint::begin_close_set(
                    driver
                        .io_context()
                        .io()
                        .resources_mut(),
                    &mut [endpoint.as_mut()],
                )
                .unwrap();
            }
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    #[test]
    fn peer_and_endpoint_cutoffs_defer_requeues_and_ignore_stale_owners() {
        run_role(|| async {
            let mut driver = RoleDriver::start(crate::app::core::test_support::test_core()).unwrap();
            let (stream, _peer) = StdUnixStream::pair().unwrap();
            let mut endpoint = pending_endpoint(stream.into(), true, true);
            let mut io = driver.io_context();
            let (resources, ready) = io
                .io()
                .resources_and_endpoint_ready();
            endpoint.open(resources, ready);
            let source = endpoint
                .source()
                .unwrap();
            let peer_queue = Arc::clone(
                &driver
                    .io
                    .peer_ready,
            );
            let endpoint_queue = Arc::clone(
                &driver
                    .io
                    .endpoint_ready,
            );
            peer_queue
                .waker(source)
                .wake_by_ref();
            let mut trace = Vec::new();
            assert_eq!(
                driver.dispatch_peer_turn(|_, ready| {
                    assert_eq!(ready, source);
                    trace.push("peer");
                    peer_queue
                        .waker(source)
                        .wake_by_ref();
                }),
                1
            );
            assert_eq!(
                driver.dispatch_endpoint_turn(|_, ready| {
                    assert_eq!(ready, source);
                    trace.push("endpoint");
                    endpoint_queue
                        .waker(source)
                        .wake_by_ref();
                }),
                1
            );
            assert_eq!(trace, ["peer", "endpoint"]);
            assert_eq!(peer_queue.len(), 1);
            assert_eq!(endpoint_queue.len(), 1);
            assert_eq!(driver.dispatch_peer_turn(|_, _| trace.push("next peer")), 1);
            crate::runtime::NativeEndpoint::begin_close_set(
                driver
                    .io_context()
                    .io()
                    .resources_mut(),
                &mut [endpoint.as_mut()],
            )
            .unwrap();
            // The closed, ownerless identity still consumes its cutoff slot without routing a callback.
            driver.dispatch_endpoints();
            assert_eq!(endpoint_queue.len(), 0);
            assert_eq!(endpoint.pending_write_bytes(), 0);
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    #[test]
    fn deadline_callback_can_rearm_and_release_a_parser_before_the_next_turn() {
        use crate::deadline::{DeadlineKind, DeadlineOwner};
        use crate::emulator::input::{InputOwner, InputParserHandle};

        run_role(|| async {
            let mut driver = RoleDriver::start(crate::app::core::test_support::test_core()).unwrap();
            let root = driver
                .io
                .core
                .shared_state();
            let core = root.as_ref();
            let mut parser = Some(
                core.server_borrow()
                    .with_input(None, |input| InputParserHandle::new(input, InputOwner::default())),
            );
            let parser_owner = DeadlineOwner::Input(
                parser
                    .as_ref()
                    .unwrap()
                    .owner(),
            );
            let mux = core.mux_borrow();
            let order = mux
                .deadlines()
                .new_deadline_order();
            let now = Instant::now();
            mux.deadlines()
                .arm(DeadlineOwner::Role, DeadlineKind::ServerTidy, order, now);
            mux.deadlines()
                .arm(
                    parser_owner,
                    DeadlineKind::InputGround,
                    mux.deadlines()
                        .new_deadline_order(),
                    now,
                );
            let mut trace = Vec::new();
            assert_eq!(
                driver.dispatch_deadline_turn(|_io, due| {
                    trace.push(due.kind);
                    assert_eq!(due.kind, DeadlineKind::ServerTidy);
                    mux.deadlines()
                        .arm(DeadlineOwner::Role, due.kind, order, now);
                    core.server_borrow()
                        .with_input(None, |input| {
                            parser
                                .take()
                                .unwrap()
                                .release(input)
                        });
                    assert_eq!(crate::emulator::test_support::input::registered_parser_count(core), 0);
                    assert!(
                        !mux.deadlines()
                            .is_armed(parser_owner, DeadlineKind::InputGround)
                    );
                }),
                1
            );
            assert_eq!(
                driver.dispatch_deadline_turn(|_io, due| {
                    trace.push(due.kind);
                    assert!(
                        !mux.deadlines()
                            .disarm(due.owner, due.kind)
                    );
                }),
                1
            );
            assert_eq!(trace, [DeadlineKind::ServerTidy, DeadlineKind::ServerTidy]);
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    mod job_registry {
        use super::*;
        use crate::kernel::identity::JobId;
        use tokio::sync::mpsc::error::TrySendError;

        /// Given no jobs, when a context queries or mutates a missing job, then the registry stays empty.
        #[test]
        fn missing_jobs_preserve_empty_registry_and_rejected_bytes() {
            // Given
            let mut state = IoState::new(crate::app::core::test_support::test_core());
            let missing = JobId::new(1).expect("nonzero job id");
            let bytes = b"input-\xff";

            // When
            let mut context = state.context();
            let context = context.process_io();
            context
                .jobs_mut()
                .close(missing);
            let result = context
                .jobs_mut()
                .write(missing, bytes);

            // Then
            let Err(TrySendError::Closed(rejected)) = result else {
                panic!("missing job did not reject input as closed: {result:?}");
            };
            assert_eq!(rejected, bytes);
            assert_eq!(
                context
                    .jobs()
                    .status(missing),
                None
            );
            assert_eq!(
                context
                    .jobs_mut()
                    .take_output(missing),
                None
            );
            assert_eq!(
                context
                    .jobs_mut()
                    .take_lines(missing),
                None
            );
            assert!(
                context
                    .jobs()
                    .is_empty()
            );
            assert!(
                state
                    .context()
                    .process_io()
                    .jobs()
                    .is_empty()
            );
        }
    }

    #[test]
    fn role_driver_signals_run_in_a_fresh_sandbox() {
        run_isolated_child(SIGNAL_CHILD_ENV, SIGNAL_CHILD_TEST);
    }

    #[test]
    fn role_driver_signal_child() -> io::Result<()> {
        if std::env::var_os(SIGNAL_CHILD_ENV).is_none() {
            return Ok(());
        }

        use crate::runtime::BootstrapSignals;
        let signals = BootstrapSignals::block()?;
        run_role(|| async {
            let owner = crate::app::core::test_support::test_core();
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
                (Signal::SIGWINCH as i32, 1),
                (Signal::SIGCONT as i32, 1),
                (Signal::SIGTERM as i32, 1),
                (Signal::SIGUSR2 as i32, SIGNAL_DISPATCH_QUANTUM + 2),
                (Signal::SIGUSR1 as i32, 1),
                (Signal::SIGINT as i32, 1),
                (Signal::SIGHUP as i32, 1),
            ];
            for (signum, count) in deliveries {
                deliver_counted_signals(signum, count);
            }

            driver
                .wait_for_progress()
                .await?;
            let mut trace = Vec::new();
            assert_eq!(driver.dispatch_signal_turn(|_io, signum| trace.push(signum))?, SIGNAL_DISPATCH_QUANTUM);
            assert_eq!(&trace[..3], &[Signal::SIGHUP as i32, Signal::SIGINT as i32, Signal::SIGUSR1 as i32]);
            assert!(
                trace[3..]
                    .iter()
                    .all(|signum| *signum == Signal::SIGUSR2 as i32)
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
                    Signal::SIGTERM as i32,
                    Signal::SIGCONT as i32,
                    Signal::SIGWINCH as i32,
                    Signal::SIGUSR2 as i32,
                    Signal::SIGUSR2 as i32,
                    Signal::SIGUSR2 as i32,
                    Signal::SIGUSR2 as i32,
                    Signal::SIGUSR2 as i32,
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

            raise(Signal::SIGCHLD).expect("failed to deliver child signal");
            driver
                .wait_for_progress()
                .await?;
            assert_eq!(driver.dispatch_signal_turn(|_io, signum| trace.push(signum))?, 1);
            assert_eq!(
                trace
                    .iter()
                    .filter(|signum| **signum == Signal::SIGCHLD as i32)
                    .count(),
                1
            );

            prove_signal_and_endpoint_fairness(&mut driver).await?;
            Ok(())
        })?
    }

    /// A signal backlog and a live native endpoint must both finish inside a
    /// bounded number of driver turns, and neither route may lose a fact.
    ///
    /// Each round hands the driver one more SIGUSR2 than a single dispatch
    /// turn may take, so the endpoint route always has to advance with signals
    /// still queued behind it. The endpoint is a real descriptor the driver
    /// reads itself once its readiness queues it: ingress here is native data
    /// progress, not a test-only activation.
    async fn prove_signal_and_endpoint_fairness(driver: &mut RoleDriver) -> io::Result<()> {
        use crate::runtime::NativeEndpoint;

        const ROUNDS: usize = 3;
        const TURN_LIMIT: usize = 16;
        const CHUNK: &[u8] = b"native endpoint progress";

        let mut context = driver.io_context();
        let baseline_tasks = context
            .io()
            .resources()
            .tracked_task_count();
        let (endpoint_stream, mut peer) = StdUnixStream::pair()?;
        let mut endpoint = pending_endpoint(OwnedFd::from(endpoint_stream), true, true);
        let mut io = driver.io_context();
        let (resources, ready) = io
            .io()
            .resources_and_endpoint_ready();
        endpoint.open(resources, ready);
        // Opening queues the endpoint once so that its first service arms the
        // readiness waker. With nothing to read yet, that service reads nothing.
        timeout(Duration::from_millis(250), driver.wait_for_progress())
            .await
            .expect("an opened endpoint did not queue itself")?;
        driver.dispatch_endpoint_turn(|_, source| {
            if endpoint.is_source(source) {
                let _ = endpoint.service();
            }
        });
        assert!(
            endpoint
                .ingress()
                .is_empty()
        );

        let mut delivered = 0;
        let mut dispatched = 0;
        let mut written = Vec::new();
        for _ in 0..ROUNDS {
            peer.write_all(CHUNK)?;
            written.extend_from_slice(CHUNK);
            // Park until the reactor has reported the chunk and the endpoint
            // is queued, so the backlog below queues in front of data that is
            // already ready. Without this the round could not tell a starved
            // route apart from one that simply had nothing to dispatch yet.
            timeout(Duration::from_millis(250), driver.wait_for_progress())
                .await
                .expect("the endpoint's readiness never queued it")?;
            deliver_counted_signals(Signal::SIGUSR2 as i32, SIGNAL_DISPATCH_QUANTUM + 1);
            delivered += SIGNAL_DISPATCH_QUANTUM + 1;

            let mut round_settled = false;
            for turn in 1..=TURN_LIMIT {
                timeout(Duration::from_millis(250), driver.wait_for_progress())
                    .await
                    .expect("fairness round stopped making progress")?;

                let signals = driver.dispatch_signal_turn(|_io, signum| {
                    assert_eq!(signum, Signal::SIGUSR2 as i32, "fairness round dispatched a foreign signal");
                })?;
                dispatched += signals;

                let before = endpoint
                    .ingress()
                    .len();
                driver.dispatch_endpoint_turn(|_, source| {
                    if endpoint.is_source(source) {
                        let _ = endpoint.service();
                    }
                });
                driver.dispatch_io_turn()?;
                let ingress = endpoint
                    .ingress()
                    .len();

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
            assert_eq!(
                endpoint.ingress(),
                written.as_slice(),
                "the endpoint route reordered or duplicated native data"
            );
        }

        assert_eq!(dispatched, delivered, "signal facts were lost while the endpoint route ran");
        assert_eq!(driver.dispatch_signal_turn(|_, signum| panic!("extra signal {signum}"))?, 0);

        // The native owner really retires: with no task to join the close set
        // completes at once, its root is gone, no task was ever tracked, and
        // the peer sees EOF rather than a parked descriptor.
        NativeEndpoint::begin_close_set(
            driver
                .io_context()
                .io()
                .resources_mut(),
            &mut [endpoint.as_mut()],
        )
        .expect("failed to close native endpoint");
        assert!(
            endpoint
                .source()
                .is_none(),
            "closed endpoint kept a native source"
        );
        let mut context = driver.io_context();
        assert_eq!(
            context
                .io()
                .resources()
                .tracked_task_count(),
            baseline_tasks,
            "closed endpoint left a tracked task behind"
        );
        let mut byte = [0; 1];
        assert_eq!(peer.read(&mut byte)?, 0, "endpoint close left the peer descriptor open");
        drop(endpoint);
        Ok(())
    }

    /// An unblocked thread-directed raise completes delivery before returning, so batches cannot coalesce.
    fn deliver_counted_signals(signum: i32, count: usize) {
        let signal = Signal::try_from(signum).expect("invalid counted test signal");
        for _ in 0..count {
            raise(signal).expect("failed to deliver counted role signal");
        }
    }

    #[test]
    fn role_driver_supervision_runs_in_a_fresh_sandbox() {
        run_isolated_child(SUPERVISION_CHILD_ENV, SUPERVISION_CHILD_TEST);
    }

    #[test]
    fn role_driver_supervision_child() -> io::Result<()> {
        if std::env::var_os(SUPERVISION_CHILD_ENV).is_none() {
            return Ok(());
        }

        use crate::runtime::BootstrapSignals;
        let signals = BootstrapSignals::block()?;
        run_role(|| async {
            let mut driver = RoleDriver::start(crate::app::core::test_support::test_core())?;
            signals.restore()?;

            assert!(
                timeout(Duration::from_millis(20), driver.wait_for_progress())
                    .await
                    .is_err(),
                "empty JoinSet made the role driver immediately ready"
            );

            let (stream, _peer) = StdUnixStream::pair()?;
            let source = {
                let mut context = driver.io_context();
                let context = context.io();
                let resource = context
                    .resources_mut()
                    .try_register(UnregisteredResource::stream(tokio_stream(stream)))
                    .unwrap();
                context
                    .resources()
                    .source(resource)
                    .unwrap()
            };
            let restore_started = Rc::new(Cell::new(false));
            let attempted = Rc::clone(&restore_started);
            assert!(
                driver
                    .try_spawn_io_task(TaskMetadata::new(source, IoTaskKind::QuiesceTask), async move {
                        attempted.set(true);
                        task_exit(source)
                    },)
                    .is_err(),
                "invalid restore task was spawned without a tracked slot"
            );
            assert!(!restore_started.get());
            assert_eq!(
                driver
                    .io
                    .resources
                    .tracked_task_count(),
                0
            );

            let (stream, _peer) = StdUnixStream::pair()?;
            let (resource, source, lease, entry) = {
                let mut context = driver.io_context();
                let context = context.io();
                let resource = context
                    .resources_mut()
                    .try_register(UnregisteredResource::stream(tokio_stream(stream)))
                    .expect("failed to register saturated job stream");
                let source = context
                    .resources()
                    .source(resource)
                    .unwrap();
                let lease = context
                    .resources()
                    .try_lease_transport(resource)
                    .expect("failed to lease saturated job stream");
                (resource, source, lease, context.data_entry())
            };
            driver
                .try_spawn_io_task(TaskMetadata::new(source, IoTaskKind::Transport), async move {
                    assert!(
                        lease
                            .stream()
                            .is_some()
                    );
                    let mut producer = ResourceFlowProducer::new(source, entry);
                    for _ in 0..crate::runtime::test_support::data_entry_message_capacity() {
                        producer
                            .report_write(1)
                            .await
                            .expect("failed to saturate native data entry");
                    }
                    IoTaskExit::new(source, producer.write_fence(TerminalCause::Drained))
                })
                .unwrap_or_else(|_| panic!("failed to spawn saturated native job"));
            while driver
                .io
                .resources
                .tracked_task_count()
                != 0
            {
                driver
                    .wait_for_progress()
                    .await?;
            }
            let (data, joined) = driver.dispatch_io_turn()?;
            assert_eq!(data, crate::runtime::test_support::data_entry_message_capacity() - 1);
            assert_eq!(joined, 0);
            let mut context = driver.io_context();
            let resources = context.io();
            assert!(
                !resources
                    .resources()
                    .has_task(source)
            );
            assert_eq!(
                resources
                    .resources()
                    .lifecycle(resource)
                    .expect("saturated job root disappeared"),
                ResourceLifecycle::Active
            );

            let (stream, _peer) = StdUnixStream::pair()?;
            let (resource, source, lease) = {
                let mut context = driver.io_context();
                let context = context.io();
                let resource = context
                    .resources_mut()
                    .try_register(UnregisteredResource::stream(tokio_stream(stream)))
                    .unwrap();
                let source = context
                    .resources()
                    .source(resource)
                    .unwrap();
                let lease = context
                    .resources()
                    .try_lease_transport(resource)
                    .unwrap();
                (resource, source, lease)
            };
            let panic_runs = Rc::new(Cell::new(0));
            let task_runs = Rc::clone(&panic_runs);
            driver
                .try_spawn_io_task(TaskMetadata::new(source, IoTaskKind::Transport), async move {
                    let _lease = lease;
                    task_runs.set(task_runs.get() + 1);
                    panic!("injected native job panic")
                })
                .unwrap_or_else(|_| panic!("failed to spawn panic fixture"));
            while driver
                .io
                .resources
                .tracked_task_count()
                != 0
            {
                driver
                    .wait_for_progress()
                    .await?;
            }
            assert_eq!(panic_runs.get(), 1, "panicked task was replayed or restarted");
            assert_eq!(
                driver
                    .io
                    .resources
                    .lifecycle(resource)
                    .unwrap(),
                ResourceLifecycle::Faulted(ResourceFault::TaskFailed(TaskFailure::Panicked))
            );

            let (stream, _peer) = StdUnixStream::pair()?;
            let (resource, source, lease) = {
                let mut context = driver.io_context();
                let context = context.io();
                let resource = context
                    .resources_mut()
                    .try_register(UnregisteredResource::stream(tokio_stream(stream)))
                    .unwrap();
                let source = context
                    .resources()
                    .source(resource)
                    .unwrap();
                let lease = context
                    .resources()
                    .try_lease_transport(resource)
                    .unwrap();
                (resource, source, lease)
            };
            let cancelled = driver
                .try_spawn_io_task(TaskMetadata::new(source, IoTaskKind::Transport), async move {
                    let _lease = lease;
                    pending::<IoTaskExit>().await
                })
                .unwrap_or_else(|_| panic!("failed to spawn cancellation fixture"));
            cancelled.abort();
            while driver
                .io
                .resources
                .tracked_task_count()
                != 0
            {
                driver
                    .wait_for_progress()
                    .await?;
            }
            assert_eq!(
                driver
                    .io
                    .resources
                    .lifecycle(resource)
                    .unwrap(),
                ResourceLifecycle::Faulted(ResourceFault::TaskFailed(TaskFailure::Cancelled))
            );

            let (stream, _peer) = StdUnixStream::pair()?;
            let (resource, source, lease) = {
                let mut context = driver.io_context();
                let context = context.io();
                let resource = context
                    .resources_mut()
                    .try_register(UnregisteredResource::stream(tokio_stream(stream)))
                    .unwrap();
                let source = context
                    .resources()
                    .source(resource)
                    .unwrap();
                let lease = context
                    .resources()
                    .try_lease_transport(resource)
                    .unwrap();
                (resource, source, lease)
            };
            let (release, released) = oneshot::channel();
            driver
                .try_spawn_io_task(TaskMetadata::new(source, IoTaskKind::Transport), async move {
                    let _lease = lease;
                    let _ = released.await;
                    task_exit(source)
                })
                .unwrap_or_else(|_| panic!("failed to spawn lease fixture"));
            let mut context = driver.io_context();
            let resources = context
                .io()
                .resources_mut();
            resources
                .begin_quiesce(resource, QuiesceIntent::Close)
                .unwrap();
            assert!(matches!(
                resources.finish_quiesce(resource),
                Err(ResourceOperationError::TaskBarrierPending)
            ));
            release
                .send(())
                .expect("lease fixture stopped receiving");
            while driver
                .io
                .resources
                .tracked_task_count()
                != 0
            {
                driver
                    .wait_for_progress()
                    .await?;
            }
            let mut context = driver.io_context();
            assert!(matches!(
                context
                    .io()
                    .resources_mut()
                    .finish_quiesce(resource),
                Ok(QuiesceOutcome::Closed)
            ));

            let (descriptor, _peer) = StdUnixStream::pair()?;
            descriptor.set_nonblocking(true)?;
            let (resource, source, registration) = {
                let mut context = driver.io_context();
                let context = context.io();
                let resource = context
                    .resources_mut()
                    .try_register(UnregisteredResource::fd(OwnedFd::from(descriptor)))
                    .unwrap();
                let source = context
                    .resources()
                    .source(resource)
                    .unwrap();
                let registration = context
                    .resources()
                    .try_lease_pollable(resource)
                    .unwrap();
                context
                    .resources_mut()
                    .begin_quiesce(resource, QuiesceIntent::Suspend)
                    .unwrap();
                (resource, source, registration)
            };
            driver
                .try_spawn_io_task(TaskMetadata::new(source, IoTaskKind::QuiesceTask), async move {
                    let _registration = registration;
                    task_exit(source)
                })
                .unwrap_or_else(|_| panic!("failed to spawn tracked restore fixture"));
            while driver
                .io
                .resources
                .tracked_task_count()
                != 0
            {
                driver
                    .wait_for_progress()
                    .await?;
            }
            let mut context = driver.io_context();
            assert!(matches!(
                context
                    .io()
                    .resources_mut()
                    .finish_quiesce(resource),
                Ok(QuiesceOutcome::Suspended)
            ));

            struct RuntimeDropProbe {
                drops: Rc<Cell<usize>>,
                runtime_present: Rc<Cell<bool>>,
                root: std::sync::Weak<CoreState>,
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
                        .set(tokio::runtime::Handle::try_current().is_ok());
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
                mux.with_registry_mut(std::ptr::from_mut)
            };
            driver = std::hint::black_box(driver);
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
                    mux.with_registry_mut(std::ptr::from_mut)
                },
                "driver move changed the boxed registry address"
            );
            for _ in 0..2 {
                let (stream, _peer) = StdUnixStream::pair()?;
                let (source, lease) = {
                    let mut context = driver.io_context();
                    let context = context.io();
                    let resource = context
                        .resources_mut()
                        .try_register(UnregisteredResource::stream(tokio_stream(stream)))
                        .unwrap();
                    let source = context
                        .resources()
                        .source(resource)
                        .unwrap();
                    let lease = context
                        .resources()
                        .try_lease_transport(resource)
                        .unwrap();
                    (source, lease)
                };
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
                driver
                    .try_spawn_io_task(TaskMetadata::new(source, IoTaskKind::Transport), async move {
                        let _lease = lease;
                        let _probe = probe;
                        pending::<IoTaskExit>().await
                    })
                    .unwrap_or_else(|_| panic!("failed to spawn shutdown fixture"));
            }
            driver
                .shutdown()
                .await?;
            assert_eq!(drops.get(), 2, "shutdown left live tasks in the LocalSet");
            assert_eq!(model_accesses.get(), 2, "model owner dropped before native endpoint tasks");
            assert!(runtime_present.get(), "task leases were dropped after the role runtime");
            Ok(())
        })?
    }

    mod core_turn {
        use std::process::Command;
        use std::time::Duration;

        use tokio::time::timeout;

        use super::super::{RoleDriver, run_role};

        const CORE_TURN_CHILD_ENV: &str = "SOMA_WP7_CORE_TURN_CHILD";
        const CORE_TURN_CHILD_TEST: &str =
            "app::driver::tests::core_turn::requested_core_turn_is_consumed_once_child";

        fn run_isolated_child(environment: &str, test: &str) {
            let root = crate::test_support::repo_root();
            let executable = std::env::current_exe().expect("missing unit-test executable");
            let status = Command::new("/usr/bin/timeout")
                .args([
                    "--signal=TERM",
                    "--kill-after=2s",
                    "10s",
                    "/usr/bin/bwrap",
                    "--unshare-all",
                    "--die-with-parent",
                    "--new-session",
                    "--ro-bind",
                    "/",
                    "/",
                    "--tmpfs",
                    "/tmp",
                    "--proc",
                    "/proc",
                    "--dev",
                    "/dev",
                    "--clearenv",
                    "--setenv",
                    "PATH",
                    "/bin:/usr/bin",
                    "--setenv",
                    environment,
                    "1",
                    "--chdir",
                ])
                .arg(root)
                .arg(executable)
                .args(["--exact", test, "--nocapture", "--test-threads=1"])
                .status()
                .expect("failed to launch isolated core-turn child");
            assert!(status.success(), "isolated core-turn child failed: {status}");
        }

        #[test]
        fn requested_core_turn_is_consumed_once() {
            run_isolated_child(CORE_TURN_CHILD_ENV, CORE_TURN_CHILD_TEST);
        }

        #[test]
        fn requested_core_turn_is_consumed_once_child() {
            if std::env::var_os(CORE_TURN_CHILD_ENV).is_none() {
                return;
            }

            run_role(|| async {
                let mut driver = RoleDriver::start(crate::app::core::test_support::test_core())
                    .expect("failed to start role driver");
                driver
                    .io_context()
                    .io()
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

                driver
                    .shutdown()
                    .await
                    .expect("failed to shut down role driver");
            })
            .expect("failed to create core-turn test runtime");
        }
    }
}
