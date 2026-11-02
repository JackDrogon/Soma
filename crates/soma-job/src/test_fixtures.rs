use std::future::Future;
use std::io;
use std::sync::Arc;
use std::task::{Context, Poll};

use soma_runtime::flow::core_flow_state::IoTaskExit;
use soma_runtime::flow::data_entry_receiver::{DataEntryReceiver, data_entry};
use soma_runtime::flow::data_entry_sender::DataEntrySender;
use soma_runtime::io_context::IoContext;
use soma_runtime::io_resources::io_resources::{IoResources, TaskMetadata, TrackTaskError};
use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
use tokio::task::{AbortHandle, Id, JoinError, JoinSet};

use super::job_io::JobIo;
use super::job_registry::JobRegistry;
use super::job_transport::{JobDriverEvent, JobEventReceiver, JobEventSender, job_event_channel};

/// Shared backing for a fixture's job I/O, without installing process-wide signal receivers.
pub(crate) struct JobIoState {
    // Preserve the role driver's destruction order: resources before jobs and supervised tasks.
    resources: IoResources,
    data_sender: DataEntrySender,
    data_receiver: DataEntryReceiver,
    job_event_sender: JobEventSender,
    job_event_receiver: JobEventReceiver,
    pending_job_event: Option<JobDriverEvent>,
    endpoint_ready: Arc<EndpointReadyQueue>,
    turn_requested: bool,
    jobs: JobRegistry,
    tasks: JoinSet<IoTaskExit>,
}

impl JobIoState {
    /// Creates empty job owners and routes without spawning tasks or changing signal dispositions.
    pub(crate) fn new() -> Self {
        let (data_sender, data_receiver) = data_entry();
        let (job_event_sender, job_event_receiver) = job_event_channel();
        Self {
            resources: IoResources::default(),
            data_sender,
            data_receiver,
            job_event_sender,
            job_event_receiver,
            pending_job_event: None,
            endpoint_ready: Arc::default(),
            turn_requested: false,
            jobs: JobRegistry::default(),
            tasks: JoinSet::new(),
        }
    }

    /// Borrows the job I/O block for one synchronous operation.
    pub(crate) fn io(&mut self) -> JobIo<'_> {
        let io = IoContext::new(
            &mut self.resources,
            &mut self.tasks,
            &self.data_sender,
            &self.endpoint_ready,
            &mut self.turn_requested,
        );
        JobIo::new(io, &mut self.jobs, &self.job_event_sender)
    }

    /// Admits, spawns and tracks one resource task in this backing, as the role driver does.
    pub(crate) fn try_spawn_io_task<F>(
        &mut self,
        metadata: TaskMetadata,
        future: F,
    ) -> Result<AbortHandle, TrackTaskError>
    where
        F: Future<Output = IoTaskExit> + 'static,
    {
        IoContext::try_spawn_io_task(&mut self.resources, &mut self.tasks, metadata, future)
    }

    /// Takes one already completed supervised task, if any, without waiting.
    pub(crate) fn try_join_next(&mut self) -> Option<Result<(Id, IoTaskExit), JoinError>> {
        self.tasks
            .try_join_next_with_id()
    }

    /// Borrows transport progress queued for observation by the fixture's resource dispatcher.
    pub(crate) fn data_receiver(&mut self) -> &mut DataEntryReceiver {
        &mut self.data_receiver
    }

    /// Takes the parked job event first, then the next event in channel order.
    pub(crate) fn next_job_event(&mut self) -> Option<JobDriverEvent> {
        self.pending_job_event
            .take()
            .or_else(|| {
                self.job_event_receiver
                    .try_recv()
                    .ok()
            })
    }

    /// Parks one job event for dispatch, reporting ready while it remains parked.
    pub(crate) fn poll_job_event(&mut self, context: &mut Context<'_>) -> Poll<io::Result<()>> {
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
            Poll::Ready(None) => Poll::Ready(Err(io::Error::new(io::ErrorKind::BrokenPipe, "job route closed"))),
            Poll::Pending => Poll::Pending,
        }
    }
}

impl Default for JobIoState {
    fn default() -> Self {
        Self::new()
    }
}

// Fork probes and signal-driven dispatch belong only to this crate's own tests.
pub(crate) mod local {
    use std::future::{Future, poll_fn};
    use std::task::{Context, Poll};
    use std::time::Duration;
    use std::{io, mem, process};

    use rustix::process::Signal;
    use soma_runtime::flow::core_flow_state::IoTaskExit;
    use soma_runtime::flow::data_entry_receiver::TryDataEntry;
    use soma_runtime::io_resources::io_resources::{TaskMetadata, TrackTaskError};
    use soma_runtime::io_resources::lifecycle::TaskFailure;
    use soma_runtime::signal::SignalReceivers;
    use soma_test_harness::child_test;
    use soma_test_harness::child_test::ChildTest;
    use tokio::task;
    use tokio::task::{AbortHandle, JoinError};

    use super::JobIoState;
    use crate::job_io::JobIo;
    use crate::job_transport::JobDriverEvent;

    const CHILD_TEST: &str = "job_launch::tests::job_spawn_data::job_spawn_contract_child";
    /// Only the child-exit wake matters to these tests; no other role signal is dispatched.
    const WAKE_SIGNALS: [i32; 1] = [Signal::CHILD.as_raw()];

    /// Reruns one job spawn case in a private child process, so fork probes never touch the test harness's threads.
    pub(crate) fn private_child(case: &str) -> process::ExitStatus {
        let working_directory = child_test::repo_root().join("_ref/tmp");
        assert!(working_directory.is_dir(), "missing private child working directory");
        let output = ChildTest::new(CHILD_TEST)
            .no_core_dumps()
            .timeout(Duration::from_secs(5))
            .current_dir(&working_directory)
            .env("SOMA_JOB_SPAWN_CASE", case)
            .output();
        eprintln!("{}", String::from_utf8_lossy(&output.stdout));
        eprintln!("{}", String::from_utf8_lossy(&output.stderr));
        output.status
    }

    /// Per-turn quota of each fixture dispatch, the role driver's value.
    const DISPATCH_QUANTUM: usize = 64;

    /// The role driver's job path and nothing else: job owners, the runtime resource table and task set, the data
    /// and job event routes, and a SIGCHLD receiver that wakes a waiting test. Methods call only runtime and job
    /// steps; no other driver turn is reproduced.
    pub(crate) struct JobFixture {
        // Signals drop before all I/O owners, as in the role driver.
        signals: SignalReceivers,
        io_state: JobIoState,
    }

    impl JobFixture {
        /// Installs the child-exit receiver and creates empty owners and routes; must run inside a local runtime.
        pub(crate) fn start() -> io::Result<Self> {
            let io_state = JobIoState::new();
            Ok(Self {
                signals: SignalReceivers::install(&WAKE_SIGNALS)?,
                io_state,
            })
        }

        /// Borrows the job I/O block for one synchronous operation.
        pub(crate) fn io(&mut self) -> JobIo<'_> {
            self.io_state
                .io()
        }

        /// Admits, spawns and tracks one resource task, as the role driver does.
        pub(crate) fn try_spawn_io_task<F>(
            &mut self,
            metadata: TaskMetadata,
            future: F,
        ) -> Result<AbortHandle, TrackTaskError>
        where
            F: Future<Output = IoTaskExit> + 'static,
        {
            self.io_state
                .try_spawn_io_task(metadata, future)
        }

        /// Consumes counted signals up to the quota; tests need only the SIGCHLD wake, not a callback.
        pub(crate) fn dispatch_signal_turn(&mut self) -> usize {
            self.signals
                .dispatch_bounded(DISPATCH_QUANTUM, |_| {})
        }

        /// Records queued transport progress, then settles already completed tasks, each up to the quota.
        /// Returns both counts; a closed data route or an untracked joined task is an error.
        pub(crate) fn dispatch_io_turn(&mut self) -> io::Result<(usize, usize)> {
            let data = self.dispatch_data()?;
            let mut joined = 0;
            while joined < DISPATCH_QUANTUM {
                let Some(result) = self
                    .io_state
                    .try_join_next()
                else {
                    break;
                };
                self.observe_join(result)?;
                joined += 1;
            }
            Ok((data, joined))
        }

        /// Transfers job events in channel order up to the quota, each with no receiver borrow retained.
        pub(crate) fn dispatch_job_turn(
            &mut self,
            mut dispatch: impl FnMut(&mut JobIo<'_>, JobDriverEvent),
        ) -> usize {
            let mut dispatched = 0;
            while dispatched < DISPATCH_QUANTUM {
                let Some(event) = self
                    .io_state
                    .next_job_event()
                else {
                    break;
                };
                dispatch(&mut self.io(), event);
                dispatched += 1;
            }
            dispatched
        }

        /// Waits for a signal, a task exit, transport progress or a job event; a requested turn returns at once.
        /// Polling may settle one task exit or record one data fact, and parks one job event for the next dispatch.
        pub(crate) async fn wait_for_progress(&mut self) -> io::Result<()> {
            if mem::take(
                &mut self
                    .io_state
                    .turn_requested,
            ) {
                return Ok(());
            }
            poll_fn(|context| {
                let signal = self
                    .signals
                    .poll_progress(context);
                let task = self.poll_task(context);
                let data = self.poll_data(context);
                let job = self
                    .io_state
                    .poll_job_event(context);
                let ready = signal.is_ready() || task.is_ready() || data.is_ready() || job.is_ready();
                for result in [signal, task, data, job] {
                    if let Poll::Ready(Err(error)) = result {
                        return Poll::Ready(Err(error));
                    }
                }
                if ready { Poll::Ready(Ok(())) } else { Poll::Pending }
            })
            .await
        }

        /// Aborts every fixture task and settles each join, recording the progress facts they published.
        /// Errors if a joined task was untracked or tracked metadata outlives the join set.
        pub(crate) async fn shutdown(&mut self) -> io::Result<()> {
            self.io_state
                .tasks
                .abort_all();
            while let Some(joined) = self
                .io_state
                .tasks
                .join_next_with_id()
                .await
            {
                self.observe_join(joined)?;
                while self.dispatch_data()? != 0 {}
            }
            if self
                .io_state
                .resources
                .tracked_task_count()
                != 0
            {
                return Err(io::Error::other("task metadata remained after JoinSet shutdown"));
            }
            Ok(())
        }

        /// Records queued transport progress facts up to the quota; a closed route returns `BrokenPipe`.
        fn dispatch_data(&mut self) -> io::Result<usize> {
            let mut dispatched = 0;
            while dispatched < DISPATCH_QUANTUM {
                match self
                    .io_state
                    .data_receiver()
                    .try_recv_entry()
                {
                    TryDataEntry::Ready(fact) => {
                        // As in the role driver, flow faults stay in the resource table for their owner to read.
                        let _ = self
                            .io_state
                            .resources
                            .observe_data(fact);
                        dispatched += 1;
                    }
                    TryDataEntry::Empty => break,
                    TryDataEntry::Closed => {
                        return Err(io::Error::new(io::ErrorKind::BrokenPipe, "data entry closed"));
                    }
                }
            }
            Ok(dispatched)
        }

        /// Settles one joined task's obligation as the role driver does: a normal exit is observed, a failed join is
        /// recorded by its failure kind.
        fn observe_join(&mut self, joined: Result<(task::Id, IoTaskExit), JoinError>) -> io::Result<()> {
            match joined {
                Ok((task, exit)) => {
                    self.io_state
                        .resources
                        .task_metadata(task)
                        .ok_or_else(|| io::Error::other("joined task has no metadata"))?;
                    // As in the role driver, a mismatched or faulting exit is recorded on its resource.
                    let _ = self
                        .io_state
                        .resources
                        .observe_task_exit(task, exit);
                }
                Err(error) => {
                    let failure = if error.is_cancelled() {
                        TaskFailure::Cancelled
                    } else if error.is_panic() {
                        TaskFailure::Panicked
                    } else {
                        TaskFailure::JoinError
                    };
                    self.io_state
                        .resources
                        .observe_task_failure(error.id(), failure)
                        .map_err(|_| io::Error::other("failed task has no metadata"))?;
                }
            }
            Ok(())
        }

        fn poll_task(&mut self, context: &mut Context<'_>) -> Poll<io::Result<()>> {
            if self
                .io_state
                .tasks
                .is_empty()
            {
                return Poll::Pending;
            }
            match self
                .io_state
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

        fn poll_data(&mut self, context: &mut Context<'_>) -> Poll<io::Result<()>> {
            match self
                .io_state
                .data_receiver()
                .poll_recv(context)
            {
                Poll::Ready(Some(fact)) => {
                    let _ = self
                        .io_state
                        .resources
                        .observe_data(fact);
                    Poll::Ready(Ok(()))
                }
                Poll::Ready(None) => {
                    Poll::Ready(Err(io::Error::new(io::ErrorKind::BrokenPipe, "data entry closed")))
                }
                Poll::Pending => Poll::Pending,
            }
        }
    }
}
