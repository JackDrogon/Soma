#![allow(unsafe_code, reason = "audited OS boundary; every unsafe block carries `// SAFETY:`")]
#![allow(
    clippy::multiple_unsafe_ops_per_block,
    reason = "fork and exec sequences share one async-signal-safety argument per block"
)]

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

use super::job_registry::JobRegistry;
use super::job_transport::{JobDriverEvent, JobEventReceiver, JobEventSender, job_event_channel};
use super::process::Process;
use super::process_io::ProcessIo;

/// Shared backing for a fixture's process I/O, without installing process-wide signal receivers.
pub(crate) struct ProcessIoState {
    // Preserve the role driver's destruction order: resources before jobs and supervised tasks.
    process: Process,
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

impl ProcessIoState {
    /// Creates empty process owners and routes without spawning tasks or changing signal dispositions.
    pub(crate) fn new() -> Self {
        let (data_sender, data_receiver) = data_entry();
        let (job_event_sender, job_event_receiver) = job_event_channel();
        Self {
            process: Process::default(),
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

    /// Borrows the process I/O block for one synchronous operation.
    pub(crate) fn io(&mut self) -> ProcessIo<'_> {
        let io = IoContext::new(
            &mut self.resources,
            &mut self.tasks,
            &self.data_sender,
            &self.endpoint_ready,
            &mut self.turn_requested,
        );
        ProcessIo::new(io, &mut self.process, &mut self.jobs, &self.job_event_sender)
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

impl Default for ProcessIoState {
    fn default() -> Self {
        Self::new()
    }
}

// Fork probes and signal-driven dispatch belong only to this crate's own tests.
#[cfg(test)]
pub(crate) mod local {
    use std::future::{Future, poll_fn};
    use std::task::{Context, Poll};
    use std::time::Duration;
    use std::{env, ffi, io, mem, process, ptr};

    use nix::libc;
    use nix::sys::signal::{SaFlags, SigAction, SigHandler, SigSet, Signal};
    use nix::unistd::{ForkResult, fork};
    use rustix::process as rustix_process;
    use rustix::process::{Pid, Resource};
    use soma_kernel::environment::environment::Environment;
    use soma_runtime::flow::core_flow_state::IoTaskExit;
    use soma_runtime::flow::data_entry_receiver::TryDataEntry;
    use soma_runtime::io_resources::io_resources::{TaskMetadata, TrackTaskError};
    use soma_runtime::io_resources::lifecycle::TaskFailure;
    use soma_runtime::signal::SignalReceivers;
    use soma_test_harness::child_test::ChildTest;
    use soma_test_harness::fork::OwnedChild;
    use soma_test_harness::{allocator, child_test};
    use tokio::task;
    use tokio::task::{AbortHandle, JoinError};

    use super::ProcessIoState;
    use crate::child_envp::ChildEnvp;
    use crate::exec::_exit;
    use crate::exec_signal_state::ExecSignalState;
    use crate::exec_string::ExecString;
    use crate::job_transport::JobDriverEvent;
    use crate::pipe_pane_spawn_data::{PipePaneSpawnData, pipe_pane_child_exec};
    use crate::process::ROLE_SIGNALS;
    use crate::process_io::ProcessIo;

    const CHILD_TEST: &str = "pipe_pane_spawn_data::tests::process_spawn_contract_child";
    pub(crate) const EXPECTED_RESET_SIGNALS: [Signal; 11] = [
        Signal::SIGPIPE,
        Signal::SIGTSTP,
        Signal::SIGINT,
        Signal::SIGQUIT,
        Signal::SIGHUP,
        Signal::SIGCHLD,
        Signal::SIGCONT,
        Signal::SIGTERM,
        Signal::SIGUSR1,
        Signal::SIGUSR2,
        Signal::SIGWINCH,
    ];

    pub(crate) fn last_errno() -> i32 {
        io::Error::last_os_error()
            .raw_os_error()
            .unwrap()
    }

    pub(crate) fn private_child(case: &str) -> process::ExitStatus {
        let working_directory = child_test::repo_root().join("_ref/tmp");
        assert!(working_directory.is_dir(), "missing private child working directory");

        eprintln!("[wp3 pipe] case={case} phase=launch");
        let mut child = ChildTest::new(CHILD_TEST)
            .no_core_dumps()
            .timeout(Duration::from_secs(5))
            .current_dir(&working_directory);
        child = child.env("SOMA_PROCESS_SPAWN_CASE", case);
        if case == "wp2d-candidate" {
            // Configure the isolated process before it starts any Rust threads.
            let root = working_directory.join(format!("wp2d-exec-conformance-{}", process::id()));
            child = child
                .env("PATH", root.join("caller-bin"))
                .env("SOMA_EXEC_FIXTURE_ROOT", root);
        }
        if case.starts_with("job-unselected-env-")
            || case.starts_with("job-selected-base-")
            || case.starts_with("job-selected-cwd-")
        {
            child = child.env("HOME", "/");
        }
        let output = child.output();
        eprintln!("{}", String::from_utf8_lossy(&output.stdout));
        eprintln!("{}", String::from_utf8_lossy(&output.stderr));
        let status = output.status;
        eprintln!("[wp3 pipe] case={case} phase=complete status={status}");
        status
    }

    // nix cannot query a disposition without replacing it. Keep the libc query
    // together with installation so the fixture never fabricates a handler pointer.
    pub(crate) fn signal_action(
        signal: Signal,
        action: Option<&SigAction>,
    ) -> io::Result<(libc::sigaction, bool)> {
        let action = action
            .copied()
            .map(libc::sigaction::from);
        let default = SigAction::new(SigHandler::SigDfl, SaFlags::empty(), SigSet::empty());
        let mut previous = libc::sigaction::from(default);
        // SAFETY: initialized action storage stays live; callers only install
        // SigIgn/SigDfl, never a Rust handler. Querying with null changes nothing.
        // The fixed Linux signal range includes real-time signals absent from nix::Signal.
        unsafe {
            let result = libc::sigaction(
                signal as i32,
                action
                    .as_ref()
                    .map_or(ptr::null(), ptr::from_ref),
                &mut previous,
            );
            if result != 0 {
                return Err(io::Error::last_os_error());
            }
            let mask_empty = (1..=64).all(|signum| libc::sigismember(&previous.sa_mask, signum) == 0);
            Ok((previous, mask_empty))
        }
    }

    fn inspect_exec_signal_state(expected_mask: &SigSet) -> i32 {
        for (signal_index, signal) in EXPECTED_RESET_SIGNALS
            .into_iter()
            .enumerate()
        {
            let failure_base = 10 + signal_index as i32 * 5;
            let Ok((action, mask_empty)) = signal_action(signal, None) else {
                return failure_base;
            };
            if action.sa_sigaction != libc::SIG_DFL {
                return failure_base + 1;
            }
            if action.sa_flags & SaFlags::SA_RESTART.bits() == 0 {
                return failure_base + 2;
            }
            if !mask_empty {
                return failure_base + 3;
            }
        }

        for (signal, failure) in [(Signal::SIGTTIN, 70), (Signal::SIGTTOU, 71)] {
            let Ok((action, _)) = signal_action(signal, None) else {
                return failure;
            };
            if action.sa_sigaction != libc::SIG_IGN {
                return failure;
            }
        }

        let Ok(current_mask) = SigSet::thread_get_mask() else {
            return 80;
        };
        if current_mask != *expected_mask {
            return 80;
        }
        0
    }

    pub(crate) enum ForkChildAction<'a> {
        PipePane {
            spawn: &'a PipePaneSpawnData<'a>,
            fail_open: bool,
            cwd: Option<&'a ExecString>,
        },
        SignalState {
            signal_state: &'a ExecSignalState,
            expected_mask: &'a SigSet,
        },
    }

    // Both child paths share the same fork/exec safety and allocator contract.
    pub(crate) fn fork_test_child(action: ForkChildAction<'_>) -> OwnedChild {
        // SAFETY: parent-owned preparations remain live until the child exits.
        // The child only runs allocation-free, async-signal-safe probes/trampolines
        // and always execs or _exits, without returning to Rust or running Drop.
        let pid = unsafe {
            match fork() {
                Ok(ForkResult::Parent {
                    child,
                }) => Ok(Pid::from_raw(child.as_raw()).expect("fork returned a nonzero child PID")),
                Ok(ForkResult::Child) => {
                    allocator::forbid_child_allocations();
                    match action {
                        ForkChildAction::PipePane {
                            spawn,
                            fail_open,
                            cwd,
                        } => {
                            if let Some(cwd) = cwd
                                && cwd
                                    .chdir()
                                    .is_err()
                            {
                                _exit(1);
                            }
                            if fail_open {
                                // Force EMFILE at the real /dev/null open boundary, without fabricating an FD.
                                let limit = rustix_process::Rlimit {
                                    current: Some(0),
                                    maximum: Some(0),
                                };
                                if rustix_process::setrlimit(Resource::Nofile, limit).is_err() {
                                    _exit(82);
                                }
                            }
                            pipe_pane_child_exec(spawn)
                        }
                        ForkChildAction::SignalState {
                            signal_state,
                            expected_mask,
                        } => {
                            use rustix::process::Signal;

                            signal_state.reset_dispositions();
                            signal_state.restore_mask();
                            let result = inspect_exec_signal_state(expected_mask);
                            let pid =
                                Pid::from_raw(process::id() as i32).expect("current process PID is nonzero");
                            if rustix_process::kill_process(pid, Signal::STOP).is_err() {
                                _exit(81);
                            }
                            _exit(result);
                        }
                    }
                }
                Err(error) => Err(error),
            }
        }
        .expect("test child fork failed");
        OwnedChild::new(pid.as_raw_pid())
    }

    pub(crate) fn environment_entries(view: ChildEnvp<'_>) -> Vec<Vec<u8>> {
        // Check the actual OS table against its backing storage without dereferencing it.
        let pointers = view.pointers();
        let mut entries = Vec::new();
        for (index, bytes) in view
            .entries()
            .enumerate()
        {
            assert_eq!(bytes.last(), Some(&0), "prepared environment entry has no terminal NUL");
            let entry = &bytes[..bytes.len() - 1];
            assert!(!entry.contains(&0), "prepared environment entry contains an interior NUL");
            assert_eq!(pointers[index], bytes.as_ptr(), "environment pointer does not match its backing");
            entries.push(entry.to_vec());
        }
        assert_eq!(pointers.len(), entries.len() + 1);
        assert!(pointers[entries.len()].is_null());
        entries
    }

    pub(crate) fn parent_environment_snapshot() -> Vec<(ffi::OsString, ffi::OsString)> {
        env::vars_os().collect()
    }

    pub(crate) fn assert_parent_environment_unchanged(before: Vec<(ffi::OsString, ffi::OsString)>) {
        assert_eq!(env::vars_os().collect::<Vec<_>>(), before, "parent environment changed");
    }

    pub(crate) fn set_environment_entry(
        environment: &mut Environment,
        name: &[u8],
        value: Option<&[u8]>,
        hidden: bool,
    ) {
        match value {
            Some(value) => environment.set(name, value, hidden),
            None => environment.clear(name),
        }
    }

    /// Per-turn quota of each fixture dispatch, the role driver's value.
    const DISPATCH_QUANTUM: usize = 64;

    /// The role driver's job path and nothing else: the process role, job owners, the runtime resource table and task
    /// set, the data and job event routes, and the role signal receivers whose SIGCHLD wakes a waiting test. Methods call
    /// only runtime and process steps; no other driver turn is reproduced.
    pub(crate) struct ProcessFixture {
        // Signals drop before all I/O owners, as in the role driver.
        signals: SignalReceivers,
        io_state: ProcessIoState,
    }

    impl ProcessFixture {
        /// Installs the role signal receivers and creates empty owners and routes; must run inside a local runtime.
        pub(crate) fn start() -> io::Result<Self> {
            let io_state = ProcessIoState::new();
            Ok(Self {
                signals: SignalReceivers::install(&ROLE_SIGNALS)?,
                io_state,
            })
        }

        /// Borrows the process I/O block for one synchronous operation.
        pub(crate) fn io(&mut self) -> ProcessIo<'_> {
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

        /// Consumes counted role signals up to the quota; tests need only the SIGCHLD wake, not a callback.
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
            mut dispatch: impl FnMut(&mut ProcessIo<'_>, JobDriverEvent),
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
