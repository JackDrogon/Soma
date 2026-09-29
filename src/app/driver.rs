use std::future::{Future, poll_fn};
use std::io;
use std::num::NonZeroU64;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use tokio::runtime::Runtime;
use tokio::task::{AbortHandle, JoinError, JoinSet, LocalSet};
use tokio::time::{Instant, timeout_at};

use crate::app::core::{CoreHandle, CoreOwner, CoreState, DeferredFree, FormatStartRequest};
use crate::app::endpoint::EndpointReadyQueue;
use crate::app::file::{file_dispatch, file_shutdown_begin};
use crate::app::file_driver::{FileDriverEvent, FileEventReceiver, FileEventSender, file_event_channel};
use crate::format::{format_job_dispatch, format_shutdown_jobs};
use crate::ipc::transport::{AcceptedInput, AcceptedInputReceiver, AcceptedInputSender, accepted_input_channel};
use crate::mux::model::{ClientFileKey, ModelHandle};
use crate::process::job::{JobRegistry, JobRequest, job_dispatch, job_kill_all, job_request_dispatch};
use crate::process::job_driver::{JobDriverEvent, JobEventReceiver, JobEventSender, job_event_channel};
use crate::runtime::RoleSignalReceivers;
use crate::runtime::deadline::DueDeadline;
use crate::runtime::flow::{
    DataEntryReceiver, DataEntrySender, IoTaskExit, ResourceEpoch, TryDataEntry, data_entry,
};
use crate::runtime::io::{
    IoResources, ObservedTaskExit, ResourceBarrierState, ResourceFault, TaskFailure, TaskMetadata,
    TrackTaskError,
};
use crate::runtime::witness::watch;
use crate::terminal::tty_driver::{
    TtyDriverEvent, TtyEventReceiver, TtyEventSender, TtyTerminalCause, tty_event_channel,
};

pub(crate) const SIGNAL_DISPATCH_QUANTUM: usize = 64;
pub(crate) const DATA_DISPATCH_QUANTUM: usize = 64;
pub(crate) const DEADLINE_DISPATCH_QUANTUM: usize = 64;
pub(crate) const JOIN_DISPATCH_QUANTUM: usize = 64;
pub(crate) const PEER_DISPATCH_QUANTUM: usize = 64;
pub(crate) const PENDING_WORK_DISPATCH_QUANTUM: usize = 64;
pub(crate) const SHUTDOWN_OWNER_DEADLINE: Duration = Duration::from_secs(5);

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

pub(crate) struct RoleDriver {
    // Signals and every I/O owner drop before `io` releases the role root.
    signals: RoleSignalReceivers,
    io: IoState,
}

impl RoleDriver {
    /// Called once after the last non-exec fork, with role signals still blocked.
    pub(crate) fn start(core: CoreOwner) -> io::Result<Self> {
        Ok(Self {
            signals: RoleSignalReceivers::install()?,
            io: IoState::new(core),
        })
    }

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

    pub(crate) fn dispatch_signal_turn(
        &mut self,
        mut dispatch: impl FnMut(&mut IoContext<'_>, i32),
    ) -> io::Result<usize> {
        let Self {
            io,
            signals,
        } = self;
        Ok(signals.dispatch_bounded(SIGNAL_DISPATCH_QUANTUM, |signum| dispatch(&mut io.context(), signum)))
    }

    #[cfg(test)]
    pub(crate) fn has_pending_signals(&self) -> bool {
        self.signals
            .has_pending()
    }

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

    pub(crate) fn dispatch_tty_turn(
        &mut self,
        mut dispatch: impl FnMut(&mut IoContext<'_>, TtyDriverEvent),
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

    pub(crate) fn dispatch_job_turn(
        &mut self,
        mut dispatch: impl FnMut(&mut IoContext<'_>, JobDriverEvent),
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
                &mut self
                    .io
                    .context(),
                event,
            );
            dispatched += 1;
        }
        dispatched
    }

    /// Hand each endpoint queued at the start of this turn to `dispatch`, at
    /// most `DATA_DISPATCH_QUANTUM` of them. The cutoff is taken first: an
    /// endpoint that queues itself again while it is serviced waits for the
    /// next turn, so no endpoint is serviced twice in one turn.
    pub(crate) fn dispatch_endpoint_turn(
        &mut self,
        mut dispatch: impl FnMut(&mut IoContext<'_>, ResourceEpoch),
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
            dispatch(
                &mut self
                    .io
                    .context(),
                source,
            );
            dispatched += 1;
        }
        dispatched
    }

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
                &mut self
                    .io
                    .context(),
                event,
            );
            dispatched += 1;
        }
        dispatched
    }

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

    pub(crate) fn dispatch_deadline_turn(
        &mut self,
        mut dispatch: impl FnMut(&mut IoContext<'_>, DueDeadline),
    ) -> usize {
        let now = Instant::now();
        let revision_cutoff = self
            .io
            .core
            .deadlines_mut()
            .revision_cutoff();
        let mut dispatched = 0;
        while dispatched < DEADLINE_DISPATCH_QUANTUM {
            let Some(due) = self
                .io
                .core
                .deadlines_mut()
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

    pub(crate) fn dispatch_deferred_free_turn(
        &mut self,
        mut dispatch: impl FnMut(&mut IoContext<'_>, DeferredFree),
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

    pub(crate) fn pop_file_done(&mut self, remaining: &mut usize) -> Option<ClientFileKey> {
        self.io
            .core
            .pop_file_done(remaining)
    }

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

    pub(crate) fn pop_format_start(&mut self, remaining: &mut usize) -> Option<FormatStartRequest> {
        self.io
            .core
            .pop_format_start(remaining)
    }

    pub(crate) fn has_pending_format_start(&self) -> bool {
        self.io
            .core
            .has_format_start()
    }

    pub(crate) fn job_request_turn_cutoff(&self) -> usize {
        self.io
            .core
            .job_request_turn_cutoff(PENDING_WORK_DISPATCH_QUANTUM)
    }

    pub(crate) fn pop_job_request(&mut self, remaining: &mut usize) -> Option<JobRequest> {
        self.io
            .core
            .pop_job_request(remaining)
    }

    pub(crate) fn has_pending_job_request(&self) -> bool {
        self.io
            .core
            .has_job_request()
    }

    #[cfg(test)]
    fn signal_count_for_test(&self, signum: i32) -> usize {
        self.signals
            .delivery_count_for_test(signum)
    }

    pub(crate) fn io_context(&mut self) -> IoContext<'_> {
        self.io
            .context()
    }

    pub(crate) fn try_spawn_io_task<F>(
        &mut self,
        metadata: TaskMetadata,
        future: F,
    ) -> Result<AbortHandle, TrackTaskError>
    where
        F: Future<Output = IoTaskExit> + 'static,
    {
        self.io
            .resources
            .try_reserve_task(metadata)?;
        let handle = self
            .io
            .tasks
            .spawn_local(watch(future));
        self.io
            .resources
            .track_reserved_task(handle.id(), metadata);
        Ok(handle)
    }

    pub(crate) fn try_register_continuation(
        &mut self,
        id: PendingContinuationId,
        source: ResourceEpoch,
    ) -> Result<(), ContinuationRegistrationError> {
        self.io
            .try_register_continuation(id, source)
    }

    pub(crate) fn try_register_continuation_set(
        &mut self,
        sources: &[ResourceEpoch],
    ) -> Result<PendingContinuationId, ContinuationRegistrationError> {
        self.io
            .try_register_continuation_set(sources)
    }

    pub(crate) fn take_continuation_outcome(
        &mut self,
        id: PendingContinuationId,
    ) -> Option<ContinuationOutcome> {
        self.io
            .take_continuation_outcome(id)
    }

    pub(crate) async unsafe fn close_pending_owners(&mut self) -> io::Result<()> {
        let core: &CoreState = &self
            .io
            .core;
        core.begin_shutdown();
        format_shutdown_jobs(core.handle());
        file_shutdown_begin(
            &mut self
                .io
                .context(),
        );
        job_kill_all(
            &mut self
                .io
                .context(),
        );

        let deadline = Instant::now() + SHUTDOWN_OWNER_DEADLINE;
        loop {
            let mut format_remaining = self.format_start_turn_cutoff();
            let mut file_remaining = self.file_done_turn_cutoff();
            let mut job_remaining = self.job_request_turn_cutoff();
            self.dispatch_io_turn()?;
            job_request_dispatch(self, &mut job_remaining);
            job_dispatch(self);
            format_job_dispatch(self, &mut format_remaining);
            file_dispatch(self, &mut file_remaining);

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

    /// Join every tracked task and settle the pending continuations.
    ///
    /// Three records bracket the teardown. `before` and `joined` are taken
    /// here, around the joins, and are full censuses because the driver still
    /// owns everything they interrogate. The last one, `after`, is recorded by
    /// the role itself once this driver and the role process are gone: asking
    /// "did shutdown release everything" from inside the driver would
    /// photograph the role while it is still holding the answer.
    pub(crate) async fn shutdown(&mut self) -> io::Result<()> {
        crate::runtime::probe::record_shutdown_phase(
            "before",
            &mut self
                .io
                .context(),
        );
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
        self.io
            .fail_pending_continuations(ContinuationFailure::Shutdown);
        if self
            .io
            .resources
            .tracked_task_count()
            != 0
        {
            return Err(io::Error::other("task metadata remained after JoinSet shutdown"));
        }
        crate::runtime::probe::record_shutdown_phase(
            "joined",
            &mut self
                .io
                .context(),
        );
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct PendingContinuationId(NonZeroU64);

impl PendingContinuationId {
    pub(crate) const fn new(raw: u64) -> Option<Self> {
        match NonZeroU64::new(raw) {
            Some(raw) => Some(Self(raw)),
            None => None,
        }
    }

    pub(crate) const fn get(self) -> u64 {
        self.0
            .get()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CoreStep {
    Complete,
    Pending(PendingContinuationId),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ContinuationFailure {
    Cancelled,
    Panicked,
    JoinError,
    Stale,
    ProtocolViolation,
    OutstandingLease,
    Shutdown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ContinuationOutcome {
    Completed,
    Failed(ContinuationFailure),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ContinuationRegistrationError {
    Duplicate,
    DuplicateSource,
    EmptySourceSet,
    IdentifierExhausted,
    StaleSource,
    StorageUnavailable,
}

struct PendingContinuationSource {
    source: ResourceEpoch,
    failure: Option<ContinuationFailure>,
    resolved: bool,
}

struct PendingContinuation {
    id: PendingContinuationId,
    sources: Vec<PendingContinuationSource>,
    outcome: Option<ContinuationOutcome>,
}

impl PendingContinuation {
    fn try_new(
        id: PendingContinuationId,
        sources: &[ResourceEpoch],
        resources: &IoResources,
    ) -> Result<Self, ContinuationRegistrationError> {
        if sources.is_empty() {
            return Err(ContinuationRegistrationError::EmptySourceSet);
        }
        for (index, source) in sources
            .iter()
            .enumerate()
        {
            if sources[..index].contains(source) {
                return Err(ContinuationRegistrationError::DuplicateSource);
            }
        }

        let mut pending_sources = Vec::new();
        pending_sources
            .try_reserve_exact(sources.len())
            .map_err(|_| ContinuationRegistrationError::StorageUnavailable)?;
        for source in sources {
            let (failure, resolved) = match resources.barrier_state(*source) {
                Ok(ResourceBarrierState::Pending) => (None, false),
                Ok(ResourceBarrierState::Ready) => (None, true),
                Ok(ResourceBarrierState::Faulted(fault)) => {
                    (Some(continuation_failure(fault)), !resources.has_task(*source))
                }
                Err(_) => return Err(ContinuationRegistrationError::StaleSource),
            };
            pending_sources.push(PendingContinuationSource {
                source: *source,
                failure,
                resolved,
            });
        }

        let mut pending = Self {
            id,
            sources: pending_sources,
            outcome: None,
        };
        pending.finish_if_resolved();
        Ok(pending)
    }

    fn observe(&mut self, source: ResourceEpoch, outcome: ContinuationOutcome, resolved: bool) {
        let Some(pending) = self
            .sources
            .iter_mut()
            .find(|pending| pending.source == source && !pending.resolved)
        else {
            return;
        };
        if let ContinuationOutcome::Failed(failure) = outcome
            && pending
                .failure
                .is_none()
        {
            pending.failure = Some(failure);
        }
        pending.resolved = resolved;
        self.finish_if_resolved();
    }

    fn resolve_recorded_failure(&mut self, source: ResourceEpoch) {
        let Some(pending) = self
            .sources
            .iter_mut()
            .find(|pending| pending.source == source && !pending.resolved)
        else {
            return;
        };
        if pending
            .failure
            .is_some()
        {
            pending.resolved = true;
            self.finish_if_resolved();
        }
    }

    fn fail_unresolved(&mut self, failure: ContinuationFailure, resources: &IoResources) {
        for pending in &mut self.sources {
            if pending.resolved {
                continue;
            }
            if pending
                .failure
                .is_none()
            {
                pending.failure = Some(failure);
            }
            pending.resolved = !resources.has_task(pending.source);
        }
        self.finish_if_resolved();
    }

    fn finish_if_resolved(&mut self) {
        if self
            .outcome
            .is_some()
            || self
                .sources
                .iter()
                .any(|source| !source.resolved)
        {
            return;
        }
        self.outcome = Some(
            self.sources
                .iter()
                .find_map(|source| source.failure)
                .map(ContinuationOutcome::Failed)
                .unwrap_or(ContinuationOutcome::Completed),
        );
    }
}

fn continuation_failure(fault: ResourceFault) -> ContinuationFailure {
    match fault {
        ResourceFault::OutstandingLease => ContinuationFailure::OutstandingLease,
        ResourceFault::TaskFailed(TaskFailure::Cancelled) => ContinuationFailure::Cancelled,
        ResourceFault::TaskFailed(TaskFailure::Panicked) => ContinuationFailure::Panicked,
        ResourceFault::TaskFailed(TaskFailure::JoinError) => ContinuationFailure::JoinError,
        ResourceFault::TaskFailed(TaskFailure::Shutdown) => ContinuationFailure::Shutdown,
        ResourceFault::ProtocolViolation => ContinuationFailure::ProtocolViolation,
    }
}

fn next_continuation_id(
    continuations: &[PendingContinuation],
    mut candidate: u64,
) -> Result<(PendingContinuationId, u64), ContinuationRegistrationError> {
    for _ in 0..=continuations.len() {
        let id =
            PendingContinuationId::new(candidate).ok_or(ContinuationRegistrationError::IdentifierExhausted)?;
        candidate = if candidate == 1 { u64::MAX } else { candidate - 1 };
        if !continuations
            .iter()
            .any(|pending| pending.id == id)
        {
            return Ok((id, candidate));
        }
    }
    Err(ContinuationRegistrationError::IdentifierExhausted)
}

pub(crate) struct IoState {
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
    continuations: Vec<PendingContinuation>,
    next_continuation_id: u64,
    core_turn_requested: bool,
    // Dropped last so every task, resource, channel, and continuation is gone
    // before its binding is removed and the role root is destroyed.
    core: CoreOwner,
}

#[cfg(test)]
impl Default for IoState {
    fn default() -> Self {
        Self::new(crate::app::core::test_core())
    }
}

impl IoState {
    fn new(core: CoreOwner) -> Self {
        let (data_sender, data_receiver) = data_entry();
        let (accepted_input_sender, accepted_input_receiver) = accepted_input_channel();
        let (tty_event_sender, tty_event_receiver) = tty_event_channel();
        let (job_event_sender, job_event_receiver) = job_event_channel();
        let (file_event_sender, file_event_receiver) = file_event_channel();
        Self {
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
            peer_ready: Arc::default(),
            jobs: JobRegistry::default(),
            tasks: JoinSet::new(),
            continuations: Vec::new(),
            next_continuation_id: u64::MAX,
            core_turn_requested: false,
            core,
        }
    }

    pub(crate) fn context(&mut self) -> IoContext<'_> {
        IoContext {
            resources: &mut self.resources,
            core: &self.core,
            data_sender: &self.data_sender,
            data_receiver: &self.data_receiver,
            accepted_input_sender: &self.accepted_input_sender,
            tty_event_sender: &self.tty_event_sender,
            job_event_sender: &self.job_event_sender,
            file_event_sender: &self.file_event_sender,
            endpoint_ready: &self.endpoint_ready,
            peer_ready: &self.peer_ready,
            jobs: &mut self.jobs,
            tasks: &mut self.tasks,
            continuations: &mut self.continuations,
            next_continuation_id: &mut self.next_continuation_id,
            core_turn_requested: &mut self.core_turn_requested,
        }
    }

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

    fn take_tty_event(&mut self) -> Option<TtyDriverEvent> {
        self.pending_tty_event
            .take()
            .or_else(|| {
                self.tty_event_receiver
                    .try_recv()
                    .ok()
            })
    }

    fn take_job_event(&mut self) -> Option<JobDriverEvent> {
        self.pending_job_event
            .take()
            .or_else(|| {
                self.job_event_receiver
                    .try_recv()
                    .ok()
            })
    }

    fn take_file_event(&mut self) -> Option<FileDriverEvent> {
        self.pending_file_event
            .take()
            .or_else(|| {
                self.file_event_receiver
                    .try_recv()
                    .ok()
            })
    }

    fn observe_join(&mut self, joined: Result<(tokio::task::Id, IoTaskExit), JoinError>) -> io::Result<()> {
        match joined {
            Ok((task, exit)) => {
                let source = self
                    .resources
                    .task_metadata(task)
                    .ok_or_else(|| io::Error::other("joined task has no metadata"))?
                    .source();
                match self
                    .resources
                    .observe_task_exit(task, exit)
                {
                    Ok(ObservedTaskExit::Current {
                        metadata,
                        terminal_ready,
                    }) => {
                        if terminal_ready {
                            self.settle_continuations(metadata.source(), ContinuationOutcome::Completed);
                        } else {
                            self.resolve_failed_continuations(metadata.source());
                        }
                    }
                    Ok(ObservedTaskExit::Stale(metadata)) => self.settle_continuations(
                        metadata.source(),
                        ContinuationOutcome::Failed(ContinuationFailure::Stale),
                    ),
                    Err(_) => self.settle_continuations(
                        source,
                        ContinuationOutcome::Failed(ContinuationFailure::ProtocolViolation),
                    ),
                }
            }
            Err(error) => {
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
                let continuation_failure = match failure {
                    TaskFailure::Cancelled => ContinuationFailure::Cancelled,
                    TaskFailure::Panicked => ContinuationFailure::Panicked,
                    TaskFailure::JoinError => ContinuationFailure::JoinError,
                    TaskFailure::Shutdown => ContinuationFailure::Shutdown,
                };
                let (metadata, stale) = self
                    .resources
                    .observe_task_failure(task, failure)
                    .map_err(|_| io::Error::other("failed task has no metadata"))?;
                if task_kind == crate::runtime::io::IoTaskKind::TtyRestore {
                    return Err(io::Error::other("tracked TTY restoration task failed"));
                }
                if task_kind == crate::runtime::io::IoTaskKind::TtyActive && !stale {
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
                self.settle_continuations(
                    metadata.source(),
                    ContinuationOutcome::Failed(if stale {
                        ContinuationFailure::Stale
                    } else {
                        continuation_failure
                    }),
                );
            }
        }
        Ok(())
    }

    fn observe_data(&mut self, fact: crate::runtime::flow::DataFact) {
        match self
            .resources
            .observe_data(fact)
        {
            Ok(Some(observation)) if observation.terminal_ready => {
                self.settle_continuations(observation.source, ContinuationOutcome::Completed);
            }
            Ok(_) => {}
            Err((source, _)) => self.settle_continuations(
                source,
                ContinuationOutcome::Failed(ContinuationFailure::ProtocolViolation),
            ),
        }
    }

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

    fn try_register_continuation(
        &mut self,
        id: PendingContinuationId,
        source: ResourceEpoch,
    ) -> Result<(), ContinuationRegistrationError> {
        if self
            .continuations
            .iter()
            .any(|pending| pending.id == id)
        {
            return Err(ContinuationRegistrationError::Duplicate);
        }
        let pending = PendingContinuation::try_new(id, &[source], &self.resources)?;
        self.continuations
            .try_reserve(1)
            .map_err(|_| ContinuationRegistrationError::StorageUnavailable)?;
        self.continuations
            .push(pending);
        Ok(())
    }

    fn try_register_continuation_set(
        &mut self,
        sources: &[ResourceEpoch],
    ) -> Result<PendingContinuationId, ContinuationRegistrationError> {
        let (id, next_id) = self.next_continuation_id()?;
        let pending = PendingContinuation::try_new(id, sources, &self.resources)?;
        self.continuations
            .try_reserve(1)
            .map_err(|_| ContinuationRegistrationError::StorageUnavailable)?;
        self.continuations
            .push(pending);
        self.next_continuation_id = next_id;
        Ok(id)
    }

    fn next_continuation_id(&self) -> Result<(PendingContinuationId, u64), ContinuationRegistrationError> {
        next_continuation_id(&self.continuations, self.next_continuation_id)
    }

    fn settle_continuations(&mut self, source: ResourceEpoch, outcome: ContinuationOutcome) {
        let resolved = matches!(outcome, ContinuationOutcome::Completed)
            || !self
                .resources
                .has_task(source);
        for continuation in &mut self.continuations {
            if continuation
                .outcome
                .is_none()
            {
                continuation.observe(source, outcome, resolved);
            }
        }
    }

    fn resolve_failed_continuations(&mut self, source: ResourceEpoch) {
        for continuation in &mut self.continuations {
            if continuation
                .outcome
                .is_none()
            {
                continuation.resolve_recorded_failure(source);
            }
        }
    }

    fn fail_pending_continuations(&mut self, failure: ContinuationFailure) {
        let resources = &self.resources;
        for continuation in &mut self.continuations {
            if continuation
                .outcome
                .is_none()
            {
                continuation.fail_unresolved(failure, resources);
            }
        }
    }

    fn take_continuation_outcome(&mut self, id: PendingContinuationId) -> Option<ContinuationOutcome> {
        let index = self
            .continuations
            .iter()
            .position(|continuation| {
                continuation.id == id
                    && continuation
                        .outcome
                        .is_some()
            })?;
        self.continuations
            .swap_remove(index)
            .outcome
    }
}

pub(crate) struct IoContext<'root> {
    resources: &'root mut IoResources,
    core: &'root CoreState,
    data_sender: &'root DataEntrySender,
    /// Read only for the resource census, which needs the queue depth the
    /// sender cannot distinguish from an outstanding reservation.
    data_receiver: &'root DataEntryReceiver,
    accepted_input_sender: &'root AcceptedInputSender,
    tty_event_sender: &'root TtyEventSender,
    job_event_sender: &'root JobEventSender,
    file_event_sender: &'root FileEventSender,
    endpoint_ready: &'root Arc<EndpointReadyQueue>,
    peer_ready: &'root Arc<EndpointReadyQueue>,
    pub(crate) jobs: &'root mut JobRegistry,
    tasks: &'root mut JoinSet<IoTaskExit>,
    continuations: &'root mut Vec<PendingContinuation>,
    next_continuation_id: &'root mut u64,
    core_turn_requested: &'root mut bool,
}

impl<'root> IoContext<'root> {
    pub(crate) fn request_core_turn(&mut self) {
        *self.core_turn_requested = true;
    }

    pub(crate) fn model_handle(&mut self) -> ModelHandle {
        CoreState::handle(self.core)
    }

    pub(crate) fn core(&self) -> &'root CoreState {
        self.core
    }

    pub(crate) fn core_handle(&self) -> CoreHandle {
        CoreState::handle(self.core())
    }

    pub(crate) const fn resources(&self) -> &IoResources {
        self.resources
    }

    /// Report the shared data entry: the one pool only the driver can see both
    /// ends of.
    ///
    /// Live tasks are not reported here. The `JoinSet` length counts unreaped
    /// slots, and a task that has finished has already dropped its future, so
    /// the length would call a settled task live; the task witnesses answer
    /// that question instead.
    pub(crate) fn census_flow(&self, census: &mut crate::runtime::census::ResourceCensus) {
        use crate::runtime::census::OwnerFamily;

        self.data_sender
            .census(
                census,
                self.data_receiver
                    .queued(),
            );
        census.cover(OwnerFamily::PublicFlow);
    }

    pub(crate) fn resources_mut(&mut self) -> &mut IoResources {
        self.resources
    }

    pub(crate) fn data_entry(&self) -> DataEntrySender {
        self.data_sender
            .clone()
    }

    pub(crate) fn accepted_input(&self) -> AcceptedInputSender {
        self.accepted_input_sender
            .clone()
    }

    pub(crate) fn tty_events(&self) -> TtyEventSender {
        self.tty_event_sender
            .clone()
    }

    pub(crate) fn job_events(&self) -> JobEventSender {
        self.job_event_sender
            .clone()
    }

    pub(crate) fn file_events(&self) -> FileEventSender {
        self.file_event_sender
            .clone()
    }

    /// The queue a fused endpoint's readiness waker reports to.
    pub(crate) fn endpoint_ready(&self) -> &Arc<EndpointReadyQueue> {
        self.endpoint_ready
    }

    /// The queue a fused IPC peer's readiness waker reports to.
    pub(crate) fn peer_ready(&self) -> &Arc<EndpointReadyQueue> {
        self.peer_ready
    }

    pub(crate) fn try_spawn_io_task<F>(
        &mut self,
        metadata: TaskMetadata,
        future: F,
    ) -> Result<AbortHandle, TrackTaskError>
    where
        F: Future<Output = IoTaskExit> + 'static,
    {
        self.resources
            .try_reserve_task(metadata)?;
        let handle = self
            .tasks
            .spawn_local(watch(future));
        self.resources
            .track_reserved_task(handle.id(), metadata);
        Ok(handle)
    }

    pub(crate) fn try_register_continuation(
        &mut self,
        id: PendingContinuationId,
        source: ResourceEpoch,
    ) -> Result<(), ContinuationRegistrationError> {
        if self
            .continuations
            .iter()
            .any(|pending| pending.id == id)
        {
            return Err(ContinuationRegistrationError::Duplicate);
        }
        let pending = PendingContinuation::try_new(id, &[source], self.resources)?;
        self.continuations
            .try_reserve(1)
            .map_err(|_| ContinuationRegistrationError::StorageUnavailable)?;
        self.continuations
            .push(pending);
        Ok(())
    }

    pub(crate) fn try_register_continuation_set(
        &mut self,
        sources: &[ResourceEpoch],
    ) -> Result<PendingContinuationId, ContinuationRegistrationError> {
        let (id, next_id) = next_continuation_id(self.continuations, *self.next_continuation_id)?;
        let pending = PendingContinuation::try_new(id, sources, self.resources)?;
        self.continuations
            .try_reserve(1)
            .map_err(|_| ContinuationRegistrationError::StorageUnavailable)?;
        self.continuations
            .push(pending);
        *self.next_continuation_id = next_id;
        Ok(id)
    }

    pub(crate) fn take_continuation_outcome(
        &mut self,
        id: PendingContinuationId,
    ) -> Option<ContinuationOutcome> {
        let index = self
            .continuations
            .iter()
            .position(|continuation| {
                continuation.id == id
                    && continuation
                        .outcome
                        .is_some()
            })?;
        self.continuations
            .swap_remove(index)
            .outcome
    }

    pub(crate) fn remove_pending_continuation(&mut self, id: PendingContinuationId) {
        if let Some(index) = self
            .continuations
            .iter()
            .position(|continuation| continuation.id == id)
        {
            self.continuations
                .swap_remove(index);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::future::pending;
    use std::io::{ErrorKind, Read, Write};
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream as StdUnixStream;
    use std::path::Path;
    use std::process::Command;
    use std::rc::Rc;
    use std::time::Duration;

    use tokio::net::UnixStream;
    use tokio::sync::oneshot;
    use tokio::time::timeout;

    use super::*;
    use crate::runtime::flow::{
        DATA_ENTRY_MESSAGE_CAPACITY, DestructiveReadResult, ResourceFlowProducer, TaskResiduals, TerminalCause,
    };
    use crate::runtime::io::{
        HandoffEndpoint, IoTaskKind, ModelLink, QuiesceIntent, QuiesceOutcome, ResourceFault, ResourceLifecycle,
        ResourceOperationError, TransportTaskResource, UnregisteredResource,
    };

    const SIGNAL_CHILD_ENV: &str = "SOMA_WP3B_ROLE_SIGNAL_CHILD";
    const SIGNAL_CHILD_TEST: &str = "app::driver::tests::role_driver_signal_child";
    const SUPERVISION_CHILD_ENV: &str = "SOMA_WP3C_SUPERVISION_CHILD";
    const SUPERVISION_CHILD_TEST: &str = "app::driver::tests::role_driver_supervision_child";

    fn tokio_stream(stream: StdUnixStream) -> UnixStream {
        stream
            .set_nonblocking(true)
            .expect("failed to make test stream nonblocking");
        UnixStream::from_std(stream).expect("failed to create Tokio test stream")
    }

    fn task_exit(source: ResourceEpoch) -> IoTaskExit {
        let producer = ResourceFlowProducer::new(source, data_entry().0);
        IoTaskExit::new(
            source,
            producer.read_fence(TerminalCause::Drained),
            producer.write_fence(TerminalCause::Drained),
            TaskResiduals::default(),
        )
    }

    fn register_stream(io: &mut IoState, model_id: u64) -> (ResourceEpoch, TransportTaskResource) {
        let (stream, _peer) = StdUnixStream::pair().expect("failed to create continuation stream");
        let mut context = io.context();
        let resource = context
            .resources_mut()
            .try_register(
                UnregisteredResource::stream(tokio_stream(stream)),
                ModelLink::Job(crate::runtime::identity::JobId::new(model_id).unwrap()),
            )
            .expect("failed to register continuation stream");
        let source = context
            .resources()
            .source(resource)
            .unwrap();
        let lease = context
            .resources()
            .try_lease_transport(resource)
            .unwrap();
        (source, lease)
    }

    async fn observe_next_task(io: &mut IoState) {
        let joined = io
            .tasks
            .join_next_with_id()
            .await
            .expect("tracked continuation task vanished");
        io.observe_join(joined)
            .expect("failed to observe continuation task");
    }

    fn run_isolated_child(environment: &str, test: &str) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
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
        let mut io = IoState::default();
        {
            let mut context = io.context();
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

        let context = io.context();
        assert_eq!(
            context
                .resources()
                .tracked_task_count(),
            0
        );
    }

    #[test]
    fn continuation_ids_reject_zero_and_round_trip() {
        assert_eq!(PendingContinuationId::new(0), None);
        let continuation = PendingContinuationId::new(7).expect("nonzero continuation ID");
        assert_eq!(continuation.get(), 7);
        assert_eq!(CoreStep::Pending(continuation), CoreStep::Pending(continuation));
    }

    #[test]
    fn continuation_sets_validate_atomically_allocate_unique_ids_and_register_late() -> io::Result<()> {
        run_role(|| async {
            let mut io = IoState::default();
            let (first, _first_lease) = register_stream(&mut io, 200);
            let (second, _second_lease) = register_stream(&mut io, 201);
            let caller_id = PendingContinuationId::new(u64::MAX).unwrap();
            io.try_register_continuation(caller_id, first)
                .unwrap();

            assert_eq!(
                io.try_register_continuation_set(&[]),
                Err(ContinuationRegistrationError::EmptySourceSet)
            );
            assert_eq!(
                io.try_register_continuation_set(&[second, second]),
                Err(ContinuationRegistrationError::DuplicateSource)
            );
            let allocated = io
                .try_register_continuation_set(&[second])
                .expect("failed to allocate continuation set");
            assert_ne!(allocated, caller_id);
            assert_eq!(allocated.get(), u64::MAX - 1);

            let stale = second;
            io.resources
                .advance_epoch_for_test(second.resource())
                .unwrap();
            assert_eq!(
                io.try_register_continuation_set(&[first, stale]),
                Err(ContinuationRegistrationError::StaleSource)
            );
            assert_eq!(
                io.continuations
                    .len(),
                2,
                "failed registration was partial"
            );

            let (late, late_lease) = register_stream(&mut io, 202);
            io.context()
                .try_spawn_io_task(TaskMetadata::new(late, IoTaskKind::Transport), async move {
                    let _lease = late_lease;
                    task_exit(late)
                })
                .unwrap_or_else(|_| panic!("failed to spawn late-registration task"));
            observe_next_task(&mut io).await;
            let late_id = io
                .try_register_continuation_set(&[late])
                .expect("joined source rejected late registration");
            assert_eq!(io.take_continuation_outcome(late_id), Some(ContinuationOutcome::Completed));
            assert_eq!(io.take_continuation_outcome(late_id), None);
            Ok(())
        })?
    }

    #[test]
    fn continuation_sets_wait_for_every_source_and_keep_failure_order() -> io::Result<()> {
        run_role(|| async {
            let mut io = IoState::default();
            let (first, first_lease) = register_stream(&mut io, 210);
            let (second, second_lease) = register_stream(&mut io, 211);
            let id = io
                .try_register_continuation_set(&[first, second])
                .expect("failed to register ordered continuation set");
            let (release_first, first_released) = oneshot::channel();
            let (release_second, second_released) = oneshot::channel();
            io.context()
                .try_spawn_io_task(TaskMetadata::new(first, IoTaskKind::Transport), async move {
                    let _lease = first_lease;
                    let _ = first_released.await;
                    task_exit(first)
                })
                .unwrap_or_else(|_| panic!("failed to spawn first continuation task"));
            io.context()
                .try_spawn_io_task(TaskMetadata::new(second, IoTaskKind::Transport), async move {
                    let _lease = second_lease;
                    let _ = second_released.await;
                    task_exit(second)
                })
                .unwrap_or_else(|_| panic!("failed to spawn second continuation task"));

            release_second
                .send(())
                .unwrap();
            observe_next_task(&mut io).await;
            assert_eq!(io.take_continuation_outcome(id), None);
            release_first
                .send(())
                .unwrap();
            observe_next_task(&mut io).await;
            assert_eq!(io.take_continuation_outcome(id), Some(ContinuationOutcome::Completed));
            assert_eq!(io.take_continuation_outcome(id), None);

            let (cancelled, cancelled_lease) = register_stream(&mut io, 212);
            let (panicked, panicked_lease) = register_stream(&mut io, 213);
            let failed = io
                .try_register_continuation_set(&[cancelled, panicked])
                .expect("failed to register failing continuation set");
            let cancelled_task = io
                .context()
                .try_spawn_io_task(TaskMetadata::new(cancelled, IoTaskKind::Transport), async move {
                    let _lease = cancelled_lease;
                    pending::<IoTaskExit>().await
                })
                .unwrap_or_else(|_| panic!("failed to spawn cancelled sibling"));
            io.context()
                .try_spawn_io_task(TaskMetadata::new(panicked, IoTaskKind::Transport), async move {
                    let _lease = panicked_lease;
                    panic!("injected continuation-set panic")
                })
                .unwrap_or_else(|_| panic!("failed to spawn panicked sibling"));

            observe_next_task(&mut io).await;
            assert_eq!(
                io.take_continuation_outcome(failed),
                None,
                "failed set completed while a sibling task was live"
            );
            cancelled_task.abort();
            observe_next_task(&mut io).await;
            assert_eq!(
                io.take_continuation_outcome(failed),
                Some(ContinuationOutcome::Failed(ContinuationFailure::Cancelled)),
                "failure selection did not follow source-set order"
            );
            let late_failed = io
                .try_register_continuation_set(&[panicked])
                .expect("faulted source rejected late registration");
            assert_eq!(
                io.take_continuation_outcome(late_failed),
                Some(ContinuationOutcome::Failed(ContinuationFailure::Panicked))
            );

            let (shutdown_source, shutdown_lease) = register_stream(&mut io, 214);
            let shutdown_id = io
                .try_register_continuation_set(&[shutdown_source])
                .expect("failed to register shutdown continuation");
            let shutdown_task = io
                .context()
                .try_spawn_io_task(TaskMetadata::new(shutdown_source, IoTaskKind::Transport), async move {
                    let _lease = shutdown_lease;
                    pending::<IoTaskExit>().await
                })
                .unwrap_or_else(|_| panic!("failed to spawn shutdown continuation task"));
            io.fail_pending_continuations(ContinuationFailure::Shutdown);
            assert_eq!(io.take_continuation_outcome(shutdown_id), None, "shutdown crossed a live task barrier");
            shutdown_task.abort();
            observe_next_task(&mut io).await;
            assert_eq!(
                io.take_continuation_outcome(shutdown_id),
                Some(ContinuationOutcome::Failed(ContinuationFailure::Shutdown))
            );
            Ok(())
        })?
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

        crate::runtime::bootstrap::block_signals()?;
        run_role(|| async {
            use crate::platform::libc_bindings::{
                SIGCHLD, SIGCONT, SIGHUP, SIGINT, SIGTERM, SIGUSR1, SIGUSR2, SIGWINCH, getpid, kill,
            };

            let owner = crate::app::core::test_core();
            let expected_core = owner.handle();
            let mut driver = RoleDriver::start(owner)?;
            assert_eq!(crate::app::core::current_core(), expected_core);
            crate::runtime::bootstrap::restore_signals()?;

            let deliveries = [
                (SIGWINCH, 1),
                (SIGCONT, 1),
                (SIGTERM, 1),
                (SIGUSR2, SIGNAL_DISPATCH_QUANTUM + 2),
                (SIGUSR1, 1),
                (SIGINT, 1),
                (SIGHUP, 1),
            ];
            for (signum, count) in deliveries {
                for expected in 1..=count {
                    assert_eq!(unsafe { kill(getpid(), signum) }, 0);
                    while driver.signal_count_for_test(signum) < expected {
                        tokio::task::yield_now().await;
                    }
                }
            }

            driver
                .wait_for_progress()
                .await?;
            let mut trace = Vec::new();
            assert_eq!(driver.dispatch_signal_turn(|_io, signum| trace.push(signum))?, SIGNAL_DISPATCH_QUANTUM);
            assert_eq!(&trace[..3], &[SIGHUP, SIGINT, SIGUSR1]);
            assert!(
                trace[3..]
                    .iter()
                    .all(|signum| *signum == SIGUSR2)
            );
            assert!(driver.has_pending_signals());

            driver
                .wait_for_progress()
                .await?;
            assert_eq!(driver.dispatch_signal_turn(|_io, signum| trace.push(signum))?, 8);
            assert_eq!(
                &trace[SIGNAL_DISPATCH_QUANTUM..],
                &[SIGTERM, SIGCONT, SIGWINCH, SIGUSR2, SIGUSR2, SIGUSR2, SIGUSR2, SIGUSR2,]
            );
            assert!(!driver.has_pending_signals());

            assert_eq!(unsafe { kill(getpid(), SIGCHLD) }, 0);
            driver
                .wait_for_progress()
                .await?;
            assert_eq!(driver.dispatch_signal_turn(|_io, signum| trace.push(signum))?, 1);
            assert_eq!(
                trace
                    .iter()
                    .filter(|signum| **signum == SIGCHLD)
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
        use crate::app::endpoint::{NativeEndpoint, begin_close_set};
        use crate::platform::libc_bindings::SIGUSR2;

        const ROUNDS: usize = 3;
        const TURN_LIMIT: usize = 16;
        const CHUNK: &[u8] = b"native endpoint progress";

        let baseline_tasks = driver
            .io_context()
            .resources()
            .tracked_task_count();
        let (endpoint_stream, mut peer) = StdUnixStream::pair()?;
        let endpoint = NativeEndpoint::create(OwnedFd::from(endpoint_stream), ModelLink::Role, true, true);
        unsafe { (*endpoint).open(&mut driver.io_context()) };
        let service = |_io: &mut IoContext<'_>, source: ResourceEpoch| unsafe {
            if (*endpoint).is_source(source) {
                let _ = (*endpoint).service();
            }
        };
        // Opening queues the endpoint once so that its first service arms the
        // readiness waker. With nothing to read yet, that service reads nothing.
        timeout(Duration::from_millis(250), driver.wait_for_progress())
            .await
            .expect("an opened endpoint did not queue itself")?;
        driver.dispatch_endpoint_turn(service);
        assert!(unsafe {
            (*endpoint)
                .ingress
                .is_empty()
        });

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
            deliver_counted_signals(driver, SIGUSR2, SIGNAL_DISPATCH_QUANTUM + 1).await;
            delivered += SIGNAL_DISPATCH_QUANTUM + 1;

            let mut round_settled = false;
            for turn in 1..=TURN_LIMIT {
                timeout(Duration::from_millis(250), driver.wait_for_progress())
                    .await
                    .expect("fairness round stopped making progress")?;

                let signals = driver.dispatch_signal_turn(|_io, signum| {
                    assert_eq!(signum, SIGUSR2, "fairness round dispatched a foreign signal");
                })?;
                dispatched += signals;

                let before = unsafe {
                    (*endpoint)
                        .ingress
                        .len()
                };
                driver.dispatch_endpoint_turn(service);
                driver.dispatch_io_turn()?;
                let ingress = unsafe {
                    (*endpoint)
                        .ingress
                        .len()
                };

                if turn == 1 {
                    assert_eq!(
                        signals, SIGNAL_DISPATCH_QUANTUM,
                        "a saturating backlog ignored the signal dispatch quantum"
                    );
                    assert!(driver.has_pending_signals(), "the round's backlog drained in a single turn");
                    assert!(ingress > before, "a queued signal backlog blocked a ready native data fact");
                }
                if ingress == written.len() && dispatched == delivered {
                    round_settled = true;
                    break;
                }
            }
            assert!(round_settled, "endpoint ingress and signal backlog did not both settle in bounded turns");
            assert_eq!(
                unsafe { &(*endpoint).ingress }.as_slice(),
                written.as_slice(),
                "the endpoint route reordered or duplicated native data"
            );
        }

        assert_eq!(dispatched, delivered, "signal facts were lost while the endpoint route ran");
        assert!(!driver.has_pending_signals());

        // The native owner really retires: with no task to join the close set
        // completes at once, its root is gone, no task was ever tracked, and
        // the peer sees EOF rather than a parked descriptor.
        assert_eq!(
            unsafe { begin_close_set(&mut driver.io_context(), &[endpoint]) }
                .expect("failed to close native endpoint"),
            CoreStep::Complete
        );
        assert!(unsafe { (*endpoint).source() }.is_none(), "closed endpoint kept a native source");
        assert_eq!(
            driver
                .io_context()
                .resources()
                .tracked_task_count(),
            baseline_tasks,
            "closed endpoint left a tracked task behind"
        );
        let mut byte = [0; 1];
        assert_eq!(peer.read(&mut byte)?, 0, "endpoint close left the peer descriptor open");
        drop(unsafe { Box::from_raw(endpoint) });
        Ok(())
    }

    /// Deliver `count` signals and wait until the role receivers have counted
    /// every one, so a later dispatch total is exact rather than racy.
    async fn deliver_counted_signals(driver: &RoleDriver, signum: i32, count: usize) {
        use crate::platform::libc_bindings::{getpid, kill};

        let mut expected = driver.signal_count_for_test(signum);
        for _ in 0..count {
            assert_eq!(unsafe { kill(getpid(), signum) }, 0);
            expected += 1;
            while driver.signal_count_for_test(signum) < expected {
                tokio::task::yield_now().await;
            }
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

        crate::runtime::bootstrap::block_signals()?;
        run_role(|| async {
            let mut driver = RoleDriver::start(crate::app::core::test_core())?;
            crate::runtime::bootstrap::restore_signals()?;

            assert!(
                timeout(Duration::from_millis(20), driver.wait_for_progress())
                    .await
                    .is_err(),
                "empty JoinSet made the role driver immediately ready"
            );

            let (stream, _peer) = StdUnixStream::pair()?;
            let source = {
                let mut context = driver.io_context();
                let resource = context
                    .resources_mut()
                    .try_register(UnregisteredResource::stream(tokio_stream(stream)), ModelLink::Role)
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
                    .try_spawn_io_task(TaskMetadata::new(source, IoTaskKind::TtyRestore), async move {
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
                let resource = context
                    .resources_mut()
                    .try_register(
                        UnregisteredResource::stream(tokio_stream(stream)),
                        ModelLink::Job(crate::runtime::identity::JobId::new(90).unwrap()),
                    )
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
            let continuation = PendingContinuationId::new(1).unwrap();
            driver
                .try_register_continuation(continuation, source)
                .expect("failed to register saturated continuation");
            driver
                .try_spawn_io_task(TaskMetadata::new(source, IoTaskKind::Transport), async move {
                    assert!(
                        lease
                            .stream()
                            .is_some()
                    );
                    let mut producer = ResourceFlowProducer::new(source, entry);
                    for byte in 0..DATA_ENTRY_MESSAGE_CAPACITY {
                        producer
                            .try_read_ready(1, |storage| {
                                storage[0] = byte as u8;
                                DestructiveReadResult::Read(1)
                            })
                            .expect("failed to saturate native data entry");
                    }
                    IoTaskExit::new(
                        source,
                        producer.read_fence(TerminalCause::Drained),
                        producer.write_fence(TerminalCause::Drained),
                        TaskResiduals::default(),
                    )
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
            assert_eq!(
                driver.take_continuation_outcome(continuation),
                None,
                "join crossed terminal fences before queued data"
            );
            let (data, joined) = driver.dispatch_io_turn()?;
            assert_eq!(data, DATA_ENTRY_MESSAGE_CAPACITY - 1);
            assert_eq!(joined, 0);
            assert_eq!(driver.take_continuation_outcome(continuation), Some(ContinuationOutcome::Completed));
            assert_eq!(
                driver
                    .io_context()
                    .resources_mut()
                    .take_task_residuals(resource)
                    .expect("saturated job root disappeared")
                    .read
                    .is_none(),
                true
            );

            let (stream, _peer) = StdUnixStream::pair()?;
            let (resource, source, lease) = {
                let mut context = driver.io_context();
                let resource = context
                    .resources_mut()
                    .try_register(
                        UnregisteredResource::stream(tokio_stream(stream)),
                        ModelLink::Job(crate::runtime::identity::JobId::new(91).unwrap()),
                    )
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
            let continuation = PendingContinuationId::new(2).unwrap();
            driver
                .try_register_continuation(continuation, source)
                .unwrap();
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
            assert_eq!(
                driver.take_continuation_outcome(continuation),
                Some(ContinuationOutcome::Failed(ContinuationFailure::Panicked))
            );
            assert_eq!(driver.take_continuation_outcome(continuation), None);

            let (stream, _peer) = StdUnixStream::pair()?;
            let (resource, source, lease) = {
                let mut context = driver.io_context();
                let resource = context
                    .resources_mut()
                    .try_register(
                        UnregisteredResource::stream(tokio_stream(stream)),
                        ModelLink::Job(crate::runtime::identity::JobId::new(96).unwrap()),
                    )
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
            let continuation = PendingContinuationId::new(4).unwrap();
            driver
                .try_register_continuation(continuation, source)
                .unwrap();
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
            assert_eq!(
                driver.take_continuation_outcome(continuation),
                Some(ContinuationOutcome::Failed(ContinuationFailure::Cancelled))
            );

            let (stream, _peer) = StdUnixStream::pair()?;
            let (resource, source, lease) = {
                let mut context = driver.io_context();
                let resource = context
                    .resources_mut()
                    .try_register(
                        UnregisteredResource::stream(tokio_stream(stream)),
                        ModelLink::Job(crate::runtime::identity::JobId::new(92).unwrap()),
                    )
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
            driver
                .io_context()
                .resources_mut()
                .begin_quiesce(resource, QuiesceIntent::Handoff)
                .unwrap();
            assert!(matches!(
                driver
                    .io_context()
                    .resources_mut()
                    .finish_quiesce(resource),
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
            assert!(matches!(
                driver
                    .io_context()
                    .resources_mut()
                    .finish_quiesce(resource),
                Ok(QuiesceOutcome::HandedOff(HandoffEndpoint::Stream(_)))
            ));

            let (descriptor, _peer) = StdUnixStream::pair()?;
            descriptor.set_nonblocking(true)?;
            let (resource, source, registration) = {
                let mut context = driver.io_context();
                let resource = context
                    .resources_mut()
                    .try_register(UnregisteredResource::fd(OwnedFd::from(descriptor)), ModelLink::Role)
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
                .try_spawn_io_task(TaskMetadata::new(source, IoTaskKind::TtyRestore), async move {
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
            assert!(matches!(
                driver
                    .io_context()
                    .resources_mut()
                    .finish_quiesce(resource),
                Ok(QuiesceOutcome::Suspended)
            ));

            let (stream, _peer) = StdUnixStream::pair()?;
            let (resource, source, lease) = {
                let mut context = driver.io_context();
                let resource = context
                    .resources_mut()
                    .try_register(
                        UnregisteredResource::stream(tokio_stream(stream)),
                        ModelLink::Job(crate::runtime::identity::JobId::new(93).unwrap()),
                    )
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
            let continuation = PendingContinuationId::new(3).unwrap();
            driver
                .try_register_continuation(continuation, source)
                .unwrap();
            driver
                .try_spawn_io_task(TaskMetadata::new(source, IoTaskKind::Transport), async move {
                    let _lease = lease;
                    task_exit(source)
                })
                .unwrap_or_else(|_| panic!("failed to spawn stale fixture"));
            driver
                .io_context()
                .resources_mut()
                .advance_epoch_for_test(resource)
                .unwrap();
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
                driver.take_continuation_outcome(continuation),
                Some(ContinuationOutcome::Failed(ContinuationFailure::Stale))
            );
            assert_eq!(
                driver
                    .io
                    .resources
                    .lifecycle(resource)
                    .unwrap(),
                ResourceLifecycle::Active,
                "stale exit rewrote the current epoch"
            );

            struct RuntimeDropProbe {
                drops: Rc<Cell<usize>>,
                runtime_present: Rc<Cell<bool>>,
                model: ModelHandle,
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
                    unsafe {
                        self.model
                            .with_registry(|_| {
                                self.model_accesses
                                    .set(
                                        self.model_accesses
                                            .get()
                                            + 1,
                                    )
                            });
                    }
                }
            }

            let drops = Rc::new(Cell::new(0));
            let runtime_present = Rc::new(Cell::new(false));
            let model_accesses = Rc::new(Cell::new(0));
            let model = driver
                .io_context()
                .model_handle();
            let model_address = unsafe { model.with_registry(|registry| std::ptr::from_mut(registry)) };
            driver = std::hint::black_box(driver);
            let moved_model = driver
                .io_context()
                .model_handle();
            assert_eq!(model, moved_model, "driver move changed the model handle");
            assert_eq!(
                model_address,
                unsafe { moved_model.with_registry(|registry| std::ptr::from_mut(registry)) },
                "driver move changed the boxed registry address"
            );
            for model_id in [94, 95] {
                let (stream, _peer) = StdUnixStream::pair()?;
                let (source, lease) = {
                    let mut context = driver.io_context();
                    let resource = context
                        .resources_mut()
                        .try_register(
                            UnregisteredResource::stream(tokio_stream(stream)),
                            ModelLink::Job(crate::runtime::identity::JobId::new(model_id).unwrap()),
                        )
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
                    model,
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
        use std::path::Path;
        use std::process::Command;
        use std::time::Duration;

        use tokio::time::timeout;

        use super::super::{RoleDriver, run_role};

        const CORE_TURN_CHILD_ENV: &str = "SOMA_WP7_CORE_TURN_CHILD";
        const CORE_TURN_CHILD_TEST: &str =
            "app::driver::tests::core_turn::requested_core_turn_is_consumed_once_child";

        fn run_isolated_child(environment: &str, test: &str) {
            let root = Path::new(env!("CARGO_MANIFEST_DIR"));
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
                let mut driver =
                    RoleDriver::start(crate::app::core::test_core()).expect("failed to start role driver");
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

                driver
                    .shutdown()
                    .await
                    .expect("failed to shut down role driver");
            })
            .expect("failed to create core-turn test runtime");
        }
    }
}
