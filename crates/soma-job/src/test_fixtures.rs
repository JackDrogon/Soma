use std::future::poll_fn;
use std::rc::Rc;
use std::task::Poll;
use std::time::Duration;
use std::{io, process};

use rustix::process::Signal;
use soma_resource::io::Io;
use soma_runtime::fd::ReactorOpener;
use soma_runtime::signal::SignalReceivers;
use soma_test_harness::child_test;
use soma_test_harness::child_test::ChildTest;
use soma_turn::scheduler::{Phase, Scheduler};

use crate::job_registry::JobRegistry;

const CHILD_TEST: &str = "job_launch::tests::job_spawn_data::job_spawn_contract_child";
/// Only the child-exit wake matters to these tests; no other role signal is dispatched.
const WAKE_SIGNALS: [i32; 1] = [Signal::CHILD.as_raw()];
/// The only phase: every job task runs here.
const JOB_PHASE: Phase = Phase::new(0);
/// Per-turn quota of the job phase, the role driver's value.
const DISPATCH_QUANTUM: usize = 64;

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

/// The role driver's job path and nothing else: the job registry over its own resource table, the scheduler that
/// runs job tasks, and a SIGCHLD receiver that wakes a waiting test.
pub(crate) struct JobFixture {
    // Signals drop before the jobs, and the jobs (cancelling their tasks) before the scheduler, as in the role driver.
    signals: SignalReceivers,
    jobs: JobRegistry,
    scheduler: Scheduler,
    // The fixture's signal path and job tasks share the same expected-child table.
    io: Rc<Io>,
}

impl JobFixture {
    /// Installs the child-exit receiver and creates an empty registry; must run inside a local runtime.
    pub(crate) fn start() -> io::Result<Self> {
        let scheduler = Scheduler::new(1);
        let io = Rc::new(Io::new(&ReactorOpener));
        Ok(Self {
            signals: SignalReceivers::install(&WAKE_SIGNALS)?,
            jobs: JobRegistry::new(Rc::clone(&io), scheduler.spawner(), JOB_PHASE),
            scheduler,
            io,
        })
    }

    /// The registry, for one synchronous operation.
    pub(crate) fn jobs(&mut self) -> &mut JobRegistry {
        &mut self.jobs
    }

    /// The role's resource table, where a test's reaper delivers exited children.
    pub(crate) fn io(&self) -> &Io {
        &self.io
    }

    /// Consumes counted signals up to the quota; tests need only the SIGCHLD wake, not a callback.
    pub(crate) fn dispatch_signal_turn(&mut self) -> usize {
        self.signals
            .dispatch_bounded(DISPATCH_QUANTUM, |_| {})
    }

    /// One turn of the job phase: job I/O loops and sessions run, leaving their reports in the registry.
    pub(crate) fn run_job_phase(&mut self) {
        self.scheduler
            .begin_turn();
        self.scheduler
            .drain(JOB_PHASE, DISPATCH_QUANTUM);
    }

    /// Waits for a signal, a runnable job task or a pending report.
    pub(crate) async fn wait_for_progress(&mut self) -> io::Result<()> {
        poll_fn(|context| {
            let signal = self
                .signals
                .poll_progress(context);
            if let Poll::Ready(Err(error)) = signal {
                return Poll::Ready(Err(error));
            }
            let runnable = self
                .scheduler
                .poll_runnable(context);
            if signal.is_ready()
                || runnable.is_ready()
                || self
                    .jobs
                    .has_reports()
            {
                return Poll::Ready(Ok(()));
            }
            Poll::Pending
        })
        .await
    }
}
