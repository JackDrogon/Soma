use std::future::{Future, poll_fn};
use std::io;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use tokio::runtime::Runtime;
use tokio::task::{AbortHandle, JoinError, JoinSet, LocalSet};
use tokio::time::{Instant, timeout_at};

use crate::app::core::{CoreOwner, CoreState, DeferredFree, FormatStartRequest};
use crate::app::endpoint::{EndpointOwner, EndpointReadyQueue, NativeEndpoint};
use crate::app::file::{file_dispatch, file_shutdown_begin};
use crate::app::file_driver::{FileDriverEvent, FileEventReceiver, FileEventSender, file_event_channel};
use crate::format::{format_job_dispatch, format_shutdown_jobs};
use crate::ipc::transport::{AcceptedInput, AcceptedInputReceiver, AcceptedInputSender, accepted_input_channel};
use crate::mux::model::ClientFileKey;
use crate::process::job::{JobRegistry, JobRequest, job_dispatch, job_kill_all, job_request_dispatch};
use crate::process::job_driver::{JobDriverEvent, JobEventReceiver, JobEventSender, job_event_channel};
use crate::process::proc::Process;
use crate::runtime::RoleSignalReceivers;
use crate::runtime::deadline::DueDeadline;
use crate::runtime::flow::{
    DataEntryReceiver, DataEntrySender, IoTaskExit, ResourceEpoch, TryDataEntry, data_entry,
};
use crate::runtime::io::{IoResources, TaskFailure, TaskMetadata, TrackTaskError};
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

    /// Services ready owner endpoints before routing events that may re-enter the registry.
    pub(crate) fn dispatch_endpoints(&mut self) {
        self.dispatch_endpoint_turn(|io, source| {
            let mut found = None;
            io.visit_owned_endpoints(|owner, endpoint| {
                let matched = endpoint.is_source(source);
                if matched {
                    found = Some((owner, endpoint.service()));
                }
                matched
            });
            // A closed endpoint queued earlier may no longer have an owner.
            let Some((owner, events)) = found else { return };
            for event in events
                .into_iter()
                .flatten()
            {
                match owner {
                    EndpointOwner::Pane(pane) => {
                        crate::mux::window::window_pane_endpoint_event(io, pane, source, &event);
                    }
                    EndpointOwner::Pipe(pane) => {
                        crate::command::cmd_pipe_pane::pipe_pane_endpoint_event(io, pane, source, &event);
                    }
                    EndpointOwner::Control(client) => {
                        crate::control::control_endpoint_event(io, client, source, &event);
                    }
                }
            }
        });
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

    /// Reclaims model owners only at the role's bounded turn boundary.
    pub(crate) fn dispatch_deferred_frees(&mut self) {
        self.dispatch_deferred_free_turn(|io, deferred| match deferred {
            DeferredFree::Client(key) => {
                if io
                    .core()
                    .with_registry(|registry| {
                        registry
                            .client(key)
                            .is_some()
                    })
                {
                    crate::app::server_client::ClientView::new(io.core(), key).free_deferred();
                }
            }
            DeferredFree::Pane(key) => {
                if io
                    .core()
                    .with_registry(|registry| {
                        registry
                            .pane(key)
                            .is_some()
                    })
                {
                    io.core()
                        .panes()
                        .reclaim_pane(key);
                }
            }
            DeferredFree::Session(key) => io
                .core()
                .sessions()
                .reclaim(key),
            DeferredFree::WinLink(key) => {
                let owner = io
                    .core()
                    .with_registry_mut(|registry| registry.remove_winlink(key));
                drop(owner);
            }
        });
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

    pub(crate) fn io_context(&mut self) -> IoContext<'_> {
        self.io
            .context()
    }

    pub(crate) fn process_mut(&mut self) -> &mut Process {
        &mut self
            .io
            .process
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

    pub(crate) async fn close_pending_owners(&mut self) -> io::Result<()> {
        let core: &CoreState = &self
            .io
            .core;
        core.begin_shutdown();
        format_shutdown_jobs(core);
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

    /// Join every tracked task.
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
pub(crate) enum CoreStep {
    Complete,
}

pub(crate) struct IoState {
    // Peers release their socket holds before the resource table drops.
    process: Process,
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
    fn new(core: CoreOwner) -> Self {
        let (data_sender, data_receiver) = data_entry();
        let (accepted_input_sender, accepted_input_receiver) = accepted_input_channel();
        let (tty_event_sender, tty_event_receiver) = tty_event_channel();
        let (job_event_sender, job_event_receiver) = job_event_channel();
        let (file_event_sender, file_event_receiver) = file_event_channel();
        Self {
            process: Process::default(),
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
            core_turn_requested: false,
            core,
        }
    }

    pub(crate) fn context(&mut self) -> IoContext<'_> {
        IoContext {
            process: &mut self.process,
            resources: &mut self.resources,
            core: &self.core,
            data_sender: &self.data_sender,
            #[cfg(soma_internal_resource_probe)]
            data_receiver: &self.data_receiver,
            accepted_input_sender: &self.accepted_input_sender,
            tty_event_sender: &self.tty_event_sender,
            job_event_sender: &self.job_event_sender,
            file_event_sender: &self.file_event_sender,
            endpoint_ready: &self.endpoint_ready,
            peer_ready: &self.peer_ready,
            jobs: &mut self.jobs,
            tasks: &mut self.tasks,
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
                self.resources
                    .task_metadata(task)
                    .ok_or_else(|| io::Error::other("joined task has no metadata"))?;
                let _ = self
                    .resources
                    .observe_task_exit(task, exit);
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
            }
        }
        Ok(())
    }

    fn observe_data(&mut self, fact: crate::runtime::flow::DataFact) {
        let _ = self
            .resources
            .observe_data(fact);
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
}

pub(crate) struct IoContext<'root> {
    process: &'root mut Process,
    resources: &'root mut IoResources,
    core: &'root CoreState,
    data_sender: &'root DataEntrySender,
    /// Read only for the resource census, which needs the queue depth the
    /// sender cannot distinguish from an outstanding reservation.
    #[cfg(soma_internal_resource_probe)]
    data_receiver: &'root DataEntryReceiver,
    accepted_input_sender: &'root AcceptedInputSender,
    tty_event_sender: &'root TtyEventSender,
    job_event_sender: &'root JobEventSender,
    file_event_sender: &'root FileEventSender,
    endpoint_ready: &'root Arc<EndpointReadyQueue>,
    peer_ready: &'root Arc<EndpointReadyQueue>,
    jobs: &'root mut JobRegistry,
    tasks: &'root mut JoinSet<IoTaskExit>,
    core_turn_requested: &'root mut bool,
}

impl<'root> IoContext<'root> {
    pub(crate) fn process(&mut self) -> &mut Process {
        self.process
    }

    #[cfg(soma_internal_resource_probe)]
    pub(crate) fn process_state(&self) -> &Process {
        self.process
    }

    pub(crate) fn request_core_turn(&mut self) {
        *self.core_turn_requested = true;
    }

    pub(crate) fn core(&self) -> &'root CoreState {
        self.core
    }

    pub(crate) fn jobs(&self) -> &JobRegistry {
        self.jobs
    }

    pub(crate) fn jobs_mut(&mut self) -> &mut JobRegistry {
        self.jobs
    }

    /// Visits pane PTY and pipe endpoints before control read/write endpoints; `true` stops the walk.
    /// The callback runs inside the owner's borrow and may touch only the endpoint it receives.
    pub(crate) fn visit_owned_endpoints(
        &self,
        mut visit: impl FnMut(EndpointOwner, &mut NativeEndpoint) -> bool,
    ) {
        let stopped = self
            .core
            .with_registry_mut(|registry| {
                for pane in registry.panes_mut() {
                    let key = pane.model_key();
                    if let Some(endpoint) = pane.endpoint_mut()
                        && visit(EndpointOwner::Pane(key), endpoint)
                    {
                        return true;
                    }
                    if let Some(endpoint) = pane.pipe_endpoint_mut()
                        && visit(EndpointOwner::Pipe(key), endpoint)
                    {
                        return true;
                    }
                }
                false
            });
        if stopped {
            return;
        }
        let clients = self
            .core
            .with_registry(|registry| registry.client_keys());
        for key in clients {
            let stopped = self
                .core
                .with_registry(|registry| {
                    let Some(state) = registry
                        .active_client(key)
                        .and_then(|client| client.control_state())
                    else {
                        return false;
                    };
                    state.visit_endpoints(|endpoint| visit(EndpointOwner::Control(key), endpoint))
                });
            if stopped {
                return;
            }
        }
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
    #[cfg(soma_internal_resource_probe)]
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
}

#[cfg(test)]
pub(crate) mod test_support {
    #![cfg(soma_internal_resource_probe)]

    use super::IoState;

    /// A driver I/O owner constructed around an isolated production role root.
    pub(crate) fn io_state() -> IoState {
        IoState::new(crate::app::core::test_support::test_core())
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

    use nix::sys::signal::{Signal, raise};
    use tokio::net::UnixStream;
    use tokio::sync::oneshot;
    use tokio::time::timeout;

    use super::*;
    use crate::runtime::flow::{DATA_ENTRY_MESSAGE_CAPACITY, ResourceFlowProducer, TerminalCause};
    use crate::runtime::io::{
        IoTaskKind, ModelLink, QuiesceIntent, QuiesceOutcome, ResourceFault, ResourceLifecycle,
        ResourceOperationError, UnregisteredResource,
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
        IoTaskExit::new(source, producer.write_fence(TerminalCause::Drained))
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
        let mut io = IoState::new(crate::app::core::test_support::test_core());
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

    mod job_registry {
        use super::*;
        use crate::runtime::identity::JobId;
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
            context
                .jobs_mut()
                .close(missing);
            context
                .jobs_mut()
                .resize(missing, 80, 24);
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

        let signals = crate::runtime::bootstrap::BootstrapSignals::block()?;
        run_role(|| async {
            let owner = crate::app::core::test_support::test_core();
            let expected_core = owner.handle();
            let mut driver = RoleDriver::start(owner)?;
            assert_eq!(
                driver
                    .io_context()
                    .core()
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
        use crate::app::endpoint::begin_close_set;

        const ROUNDS: usize = 3;
        const TURN_LIMIT: usize = 16;
        const CHUNK: &[u8] = b"native endpoint progress";

        let baseline_tasks = driver
            .io_context()
            .resources()
            .tracked_task_count();
        let (endpoint_stream, mut peer) = StdUnixStream::pair()?;
        let mut endpoint =
            crate::app::endpoint::test_support::pending_endpoint(OwnedFd::from(endpoint_stream), true, true);
        endpoint.open(&mut driver.io_context());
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
        assert_eq!(
            begin_close_set(&mut driver.io_context(), &mut [endpoint.as_mut()])
                .expect("failed to close native endpoint"),
            CoreStep::Complete
        );
        assert!(
            endpoint
                .source()
                .is_none(),
            "closed endpoint kept a native source"
        );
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

        let signals = crate::runtime::bootstrap::BootstrapSignals::block()?;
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
            driver
                .try_spawn_io_task(TaskMetadata::new(source, IoTaskKind::Transport), async move {
                    assert!(
                        lease
                            .stream()
                            .is_some()
                    );
                    let mut producer = ResourceFlowProducer::new(source, entry);
                    for _ in 0..DATA_ENTRY_MESSAGE_CAPACITY {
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
            assert_eq!(data, DATA_ENTRY_MESSAGE_CAPACITY - 1);
            assert_eq!(joined, 0);
            let resources = driver.io_context();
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
                .begin_quiesce(resource, QuiesceIntent::Close)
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
                Ok(QuiesceOutcome::Closed)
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
                    self.root
                        .upgrade()
                        .expect("role root dropped before its tasks")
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
                .io_context()
                .core()
                .handle();
            let model_address = driver
                .io_context()
                .core()
                .with_registry_mut(std::ptr::from_mut);
            driver = std::hint::black_box(driver);
            let moved_model = driver
                .io_context()
                .core()
                .handle();
            assert_eq!(model, moved_model, "driver move changed the model handle");
            assert_eq!(
                model_address,
                driver
                    .io_context()
                    .core()
                    .with_registry_mut(std::ptr::from_mut),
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
                    root: driver
                        .io_context()
                        .core()
                        .cleanup_token(),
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
                let mut driver = RoleDriver::start(crate::app::core::test_support::test_core())
                    .expect("failed to start role driver");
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
