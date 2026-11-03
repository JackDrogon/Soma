use std::collections::HashMap;
use std::io;
use std::os::fd::{OwnedFd, RawFd};
use std::rc::Rc;

use soma_child::child_signal;
use soma_child::child_signal::ChildSignal;
use soma_child::wait_status::WaitStatus;
use soma_id::identity::JobId;
use soma_log::log_bytes::LogBytes;
use soma_resource::handle::Handle;
use soma_resource::io::{DescriptorClass, Io};
use soma_resource::kind::Fd;
#[cfg(soma_internal_resource_probe)]
use soma_resource_probe::census::resource_census::{OwnerFamily, ResourceCensus};
use soma_turn::completion::Completion;
use soma_turn::scheduler::{Phase, Spawner};
use soma_turn::scope::Scope;

use crate::job::{Job, JobDelivery, JobFlags, JobRelease, JobState, JobStep};
use crate::job_completion::JobOutcome;
use crate::job_session::{JobReport, JobReports, JobSession};

/// Owned role-turn work targeting a job ID; stale IDs are handled by the registry operations.
pub enum JobRequest {
    /// Cancels the identified job, terminating a tracked child and closing its stream.
    Close(JobId),
}

/// Owns all jobs and their insertion-order index for one role, replacing tmux's `all_jobs` list.
/// IDs are never reused; shutdown seals the registry against new launches before requesting closure.
///
/// Each job's stream lives in the role's resource table; its I/O loop and session run in the role's job phase and
/// report through this registry, which the role's job pass drains.
pub struct JobRegistry {
    io: Rc<Io>,
    spawner: Spawner,
    phase: Phase,
    reports: Rc<JobReports>,
    next_id: u64,
    jobs: HashMap<JobId, Box<Job>>,
    order: Vec<JobId>,
    closing: bool,
}

impl JobRegistry {
    /// An empty registry whose job streams go into `io` and whose tasks `spawner` queues in `phase`.
    pub fn new(io: Rc<Io>, spawner: Spawner, phase: Phase) -> Self {
        Self {
            io,
            spawner,
            phase,
            reports: Rc::default(),
            next_id: 0,
            jobs: HashMap::new(),
            order: Vec::new(),
            closing: false,
        }
    }

    /// Opens job `id`'s end of its child's stream in the role's table and starts the tasks serving it: the I/O loop,
    /// the completion session, and unless `keep_write` (`JOB_KEEPWRITE`) the writer that half-closes once input drains.
    pub(super) fn open_stream(
        &self,
        id: JobId,
        pid: u32,
        descriptor: OwnedFd,
        class: DescriptorClass,
        keep_write: bool,
    ) -> io::Result<(Handle<Fd>, Scope)> {
        let handle = self
            .io
            .open_descriptor::<Fd>(descriptor, class)?;
        let child = self
            .io
            .expect_child(pid);
        let port = self
            .io
            .port(handle.reference());

        let mut tasks = Scope::default();
        self.spawner
            .spawn_io_loop(
                &mut tasks,
                "job-io",
                self.phase,
                port.clone()
                    .io_loop(),
            );

        if !keep_write {
            let writer = JobSession::new(id, port.clone(), Rc::clone(&self.reports));
            self.spawner
                .spawn(&mut tasks, "job-writer", self.phase, writer.run_writer());
        }

        let session = JobSession::new(id, port, Rc::clone(&self.reports));
        self.spawner
            .spawn(&mut tasks, "job-finish", self.phase, session.run_until_finished(child));

        Ok((handle, tasks))
    }

    /// Takes the oldest session report for the role's job pass.
    pub fn take_report(&self) -> Option<JobReport> {
        self.reports
            .pop()
    }

    /// Whether a session report is waiting for the role's job pass.
    pub fn has_reports(&self) -> bool {
        !self
            .reports
            .is_empty()
    }

    /// Reports whether the registry has been sealed against new launches.
    pub(crate) fn closing(&self) -> bool {
        self.closing
    }

    /// Consumes the next role-local serial before job admission; zero is never a valid job ID.
    /// # Panics
    /// Panics on serial overflow when overflow checks are enabled.
    pub(super) fn next_id(&mut self) -> Option<JobId> {
        self.next_id += 1;
        JobId::new(self.next_id)
    }

    /// Indexes a newly launched job under its reserved ID, preserving dispatch and summary order.
    pub(super) fn insert(&mut self, job: Box<Job>) -> JobId {
        let id = job.id();
        self.order
            .push(id);
        self.jobs
            .insert(id, job);
        id
    }

    /// Borrows a registered job for mutation; a removed or unknown ID yields `None`.
    fn get_mut(&mut self, id: JobId) -> Option<&mut Job> {
        self.jobs
            .get_mut(&id)
            .map(Box::as_mut)
    }

    /// Subscribes to a job immediately after launch, in the same synchronous step.
    ///
    /// This replaces its complete notification; the role's job pass publishes the remaining output and raw status
    /// or cancellation. Unknown jobs and jobs with a live completion return `None`. Dropping the completion leaves
    /// the job running without a complete subscription and permits a replacement waiter.
    pub fn await_completion(&mut self, id: JobId) -> Option<Completion<JobOutcome>> {
        self.get_mut(id)?
            .await_completion()
    }

    /// Applies one report, taking a notification subscription or releasing a finished or cancelled job. A taken
    /// update subscription suppresses reentrant delivery; output keeps accumulating in the stream meanwhile.
    /// A live completion receives the unread output and status, or cancellation, before the job is released.
    /// Reports for released jobs, or non-cancellation reports for cancelled jobs, do nothing.
    pub fn prepare_report(&mut self, report: JobReport) -> Option<JobStep> {
        let (JobReport::Output(id)
        | JobReport::Ended(id)
        | JobReport::Reaped(id, _)
        | JobReport::Finished(id)
        | JobReport::Cancelled(id)) = report;
        let job = self.get_mut(id)?;
        if job
            .release()
            .is_some()
            && !matches!(report, JobReport::Cancelled(_))
        {
            return None;
        }
        match report {
            JobReport::Output(_) => {
                job.notifications_mut()
                    .update
                    .take()?;
                Some(JobStep::Deliver(JobDelivery::Update {
                    job: id,
                }))
            }
            JobReport::Ended(_) => {
                if job.state() == JobState::Running {
                    job.set_state(JobState::Closed);
                }
                None
            }
            JobReport::Reaped(_, status) => {
                soma_log::log_debug!("job died {:p}: {}", job, LogBytes::new(job.command()));
                job.set_status(status);
                job.set_pid(None);
                if job.state() == JobState::Running {
                    job.set_state(JobState::Dead);
                }
                None
            }
            JobReport::Finished(_) => {
                if let Some(completion) = job.take_completion() {
                    completion.complete(JobOutcome::Finished {
                        output: job.take_output(),
                        status: job.status(),
                    });
                    return finalize_job(self, id).map(JobStep::Released);
                }
                let complete = job
                    .notifications_mut()
                    .complete
                    .take();
                if complete.is_some() {
                    return Some(JobStep::Deliver(JobDelivery::Complete {
                        job: id,
                    }));
                }
                finalize_job(self, id).map(JobStep::Released)
            }
            JobReport::Cancelled(_) => {
                if let Some(completion) = job.take_completion() {
                    completion.complete(JobOutcome::Cancelled);
                }
                finalize_job(self, id).map(JobStep::Released)
            }
        }
    }

    /// Restores a reusable subscription only to the same surviving, uncancelled job.
    /// Job IDs are never reused, so a removed job cannot be confused with a later one.
    pub fn finish_update(&mut self, delivery: JobDelivery) {
        let JobDelivery::Update {
            job: id,
        } = delivery
        else {
            unreachable!("update finish requires an update delivery");
        };
        let Some(job) = self.get_mut(id) else {
            return;
        };
        if job
            .release()
            .is_none()
        {
            job.notifications_mut()
                .update = Some(());
        }
    }

    /// Finds an unreaped job by child PID; unknown or already-reaped children yield `None`.
    fn id_by_pid(&self, pid: u32) -> Option<JobId> {
        self.jobs
            .iter()
            .find_map(|(id, job)| (job.pid() == Some(pid)).then_some(*id))
    }

    /// Port of the stop branch of `job_check_died()`: terminal-input/output stops and unknown children stay stopped;
    /// other stopped job process groups receive SIGCONT. Exits go to the resource table's child wait instead.
    pub fn child_stopped(&self, pid: u32, status: WaitStatus) {
        if self
            .id_by_pid(pid)
            .is_none()
            || status
                .stop_signal()
                .is_none()
            || status.is_terminal_stop()
        {
            return;
        }
        let _ = child_signal::signal_child_group(pid, ChildSignal::Continue);
    }

    /// Visits live jobs in insertion order; callers finish this borrow before mutation or callbacks.
    fn iter(&self) -> impl Iterator<Item = &Job> {
        self.order
            .iter()
            .filter_map(|id| {
                self.jobs
                    .get(id)
                    .map(Box::as_ref)
            })
    }

    /// Registry jobs.
    #[cfg(soma_internal_resource_probe)]
    pub const CENSUS_FAMILY: OwnerFamily = OwnerFamily::new("job");

    /// Declares that jobs hold no payload of their own: unread output and queued input stay in their streams, which
    /// the resource table reports.
    #[cfg(soma_internal_resource_probe)]
    pub fn census(&self, census: &mut ResourceCensus) {
        census.cover(Self::CENSUS_FAMILY);
    }

    /// Detaches both indexes and returns ownership for final release; stale IDs yield `None`.
    fn remove(&mut self, id: JobId) -> Option<Box<Job>> {
        let job = self
            .jobs
            .remove(&id)?;
        self.order
            .retain(|candidate| *candidate != id);
        Some(job)
    }

    /// Snapshots insertion-order IDs so subsequent dispatch may remove jobs or reenter the registry.
    pub fn ids(&self) -> Vec<JobId> {
        self.order
            .clone()
    }

    /// Whether all job owners have been removed, not merely whether their children have exited.
    pub fn is_empty(&self) -> bool {
        self.jobs
            .is_empty()
    }

    /// Cancels a job as `job_free()` does: a live child receives SIGTERM, then the stream closes and its tasks end at
    /// once. A `Cancelled` report leaves release to the next job pass; repeat or stale requests do nothing.
    pub(crate) fn close(&mut self, id: JobId) {
        let Some(job) = self.get_mut(id) else {
            return;
        };
        soma_log::log_debug!("free job {:p}: {}", job as *const Job, LogBytes::new(job.command()));
        if job
            .release()
            .is_some()
        {
            return;
        }
        job.set_release(Some(JobRelease::Close));
        if let Some(pid) = job.pid() {
            let _ = child_signal::signal_child(pid, ChildSignal::Terminate);
        }
        job.close_stream();
        self.reports
            .push(JobReport::Cancelled(id));
    }

    /// Reads the raw wait status, as `job_get_status()` does; it is zero until reaping.
    /// Returns `None` for a removed or unknown job.
    pub fn status(&self, id: JobId) -> Option<i32> {
        self.jobs
            .get(&id)
            .map(|job| job.status())
    }

    /// Transfers all output read so far to the caller, leaving none.
    /// Returns `None` for a removed or unknown job.
    pub fn take_output(&mut self, id: JobId) -> Option<Vec<u8>> {
        self.jobs
            .get(&id)
            .map(|job| job.take_output())
    }

    /// Drains complete LF-delimited output lines, removing a CR immediately before each LF.
    /// Leaves an incomplete tail unread; no complete lines yields an empty vector,
    /// while a removed or unknown job yields `None`.
    pub fn take_lines(&mut self, id: JobId) -> Option<Vec<Vec<u8>>> {
        self.jobs
            .get(&id)
            .map(|job| job.take_lines())
    }

    /// Queues bytes for the child's input; like upstream's buffered write it never waits or fails, and a cancelled or
    /// stale job drops them.
    pub fn write(&mut self, id: JobId, bytes: &[u8]) {
        if let Some(job) = self
            .jobs
            .get(&id)
        {
            job.write(bytes);
        }
    }
}

/// Port of `job_kill_all()`, sealing this registry before cancelling each job.
/// Each owner's release waits for its cancellation report; subsequent launches return `None`.
pub fn job_kill_all(jobs: &mut JobRegistry) {
    jobs.closing = true;
    for id in jobs.ids() {
        jobs.close(id);
    }
}

/// Port of `job_still_running()`: returns 1 if a Running job without NOWAIT remains, otherwise 0.
/// Reaped or terminal-I/O jobs do not keep the role waiting through this check.
pub fn job_still_running(jobs: &JobRegistry) -> i32 {
    i32::from(
        jobs.iter()
            .any(|job| {
                !job.flags()
                    .contains(JobFlags::NOWAIT)
                    && job.state() == JobState::Running
            }),
    )
}

/// One live job as tmux's `job_print_summary()` reports it.
pub struct JobSummary<'a> {
    /// Raw command bytes as launched.
    pub command: &'a [u8],
    /// The parent's end of the job's stream, absent once a cancelled job closed it.
    pub descriptor: Option<RawFd>,
    /// The child until it has been reaped.
    pub pid: Option<u32>,
    /// Raw wait status; zero until reaping.
    pub status: i32,
}

/// Snapshots live jobs in registry order for a summary report.
pub fn job_summaries(jobs: &JobRegistry) -> impl Iterator<Item = JobSummary<'_>> {
    jobs.iter()
        .map(|job| JobSummary {
            command: job
                .command()
                .as_slice(),
            descriptor: job
                .port()
                .and_then(|port| port.descriptor_number()),
            pid: job.pid(),
            status: job.status(),
        })
}

/// Applies one queued close request; stale targets are ignored.
pub fn apply_job_request(jobs: &mut JobRegistry, request: JobRequest) {
    match request {
        JobRequest::Close(id) => jobs.close(id),
    }
}

/// Rechecks a delivered completion, then releases the job, closing its stream.
pub fn finish_job_complete(jobs: &mut JobRegistry, delivery: JobDelivery) -> Option<JobId> {
    let JobDelivery::Complete {
        job: id,
    } = delivery
    else {
        unreachable!("completion finish requires a complete delivery");
    };
    finalize_job(jobs, id)
}

/// Detaches and destroys a job, closing its stream, before returning its ID for the starter's own release.
/// Removing an already-absent ID produces no release fact.
fn finalize_job(jobs: &mut JobRegistry, id: JobId) -> Option<JobId> {
    drop(jobs.remove(id)?);
    Some(id)
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::Shutdown;
    use std::os::unix::net::UnixStream;
    use std::os::unix::process::ExitStatusExt;
    use std::pin::Pin;
    use std::process::{Child, Command, Stdio};
    use std::task::{Context, Poll, Waker};
    use std::time::Duration;

    use bstr::BString;
    use rustix::process::{self, Pid, WaitOptions};
    use soma_test_harness::local_runtime as time;
    use soma_test_harness::local_runtime::run_local;

    use super::*;
    use crate::job::JobNotifications;
    use crate::test_fixtures::JobFixture;

    /// A registered job around a real, already exited child and a real socket pair; the test holds the child's end
    /// and plays its output. Its writer is not started, so input never half-closes the socket.
    struct RegisteredJob {
        id: JobId,
        pid: u32,
        status: WaitStatus,
        child: UnixStream,
    }

    /// Registers a real child's identity over a socket pair whose peer the test controls.
    fn register_child(
        jobs: &mut JobRegistry,
        pid: u32,
        command: &[u8],
        notifications: JobNotifications,
    ) -> (JobId, UnixStream) {
        let id = jobs
            .next_id()
            .unwrap();
        let (parent, child) = UnixStream::pair().unwrap();
        let (stream, tasks) = jobs
            .open_stream(id, pid, parent.into(), DescriptorClass::Pipe, /* keep_write */ true)
            .unwrap();
        jobs.insert(Box::new(Job::new(
            id,
            JobFlags::empty(),
            BString::from(command),
            pid,
            notifications,
            stream,
            tasks,
        )));
        (id, child)
    }

    fn registered_job(jobs: &mut JobRegistry, notifications: JobNotifications) -> RegisteredJob {
        let mut process = Command::new("/bin/sh")
            .args(["-c", "exit 7"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let pid = process.id();
        let (id, child) = register_child(jobs, pid, b"exit 7", notifications);
        let status = WaitStatus::from_raw(
            process
                .wait()
                .unwrap()
                .into_raw(),
        );
        RegisteredJob {
            id,
            pid,
            status,
            child,
        }
    }

    /// Runs job-phase turns until a session reports, and returns that report undispatched. Each turn consumes
    /// signals too, as the role does: the reaped test children leave a SIGCHLD that would otherwise keep every wait
    /// ready, and a wait that never sleeps never lets the reactor see the socket.
    async fn next_report(fixture: &mut JobFixture) -> JobReport {
        time::timeout(Duration::from_secs(2), async {
            loop {
                fixture.dispatch_signal_turn();
                fixture.run_job_phase();
                if let Some(report) = fixture
                    .jobs()
                    .take_report()
                {
                    return report;
                }
                fixture
                    .wait_for_progress()
                    .await
                    .unwrap();
            }
        })
        .await
        .expect("no job session report")
    }

    /// The child writes `bytes`; returns the session's report of that read.
    async fn output(fixture: &mut JobFixture, job: &mut RegisteredJob, bytes: &[u8]) -> JobReport {
        job.child
            .write_all(bytes)
            .unwrap();
        next_report(fixture).await
    }

    /// The child closes its output; returns the session's report of the EOF.
    async fn end_output(fixture: &mut JobFixture, job: &RegisteredJob) -> JobReport {
        job.child
            .shutdown(Shutdown::Write)
            .unwrap();
        next_report(fixture).await
    }

    fn released(step: JobStep) -> JobId {
        let JobStep::Released(released) = step else {
            panic!("expected release without completion")
        };
        released
    }

    fn delivered(step: JobStep) -> JobDelivery {
        let JobStep::Deliver(delivery) = step else {
            panic!("expected notification before release")
        };
        delivery
    }

    /// Applies the next queued cancellation, which must be the only release report from repeated closes.
    fn release_cancelled(jobs: &mut JobRegistry, id: JobId) {
        let report = jobs
            .take_report()
            .expect("cancelled report");
        assert_eq!(report, JobReport::Cancelled(id));
        assert_eq!(
            released(
                jobs.prepare_report(report)
                    .expect("cancelled job releases once")
            ),
            id
        );
        assert!(
            jobs.take_report()
                .is_none(),
            "cancellation is one-shot"
        );
        assert!(
            jobs.prepare_report(report)
                .is_none(),
            "released jobs ignore stale reports"
        );
    }

    /// Whether the parent's end is closed, as the child would see it: a read returns EOF at once.
    fn parent_closed(job: &mut RegisteredJob) -> bool {
        job.child
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        job.child
            .read(&mut [0])
            .unwrap()
            == 0
    }

    /// C job.c:309–315 exposes buffered output to update, and its owner may close the job reentrantly; job.c:269–286
    /// closes the descriptor at once.
    #[test]
    fn update_sees_output_and_may_close_the_job_reentrantly() {
        run_local(|| async {
            // Given
            let mut fixture = JobFixture::start().unwrap();
            let mut job = registered_job(fixture.jobs(), JobNotifications::OUTPUT);
            let report = output(&mut fixture, &mut job, b"first\0\xfe").await;

            // When
            let jobs = fixture.jobs();
            let step = jobs
                .prepare_report(report)
                .expect("subscribed output delivery");
            let delivery = delivered(step);
            let first = jobs.take_output(job.id);
            let report = output(&mut fixture, &mut job, b"nested-\xff").await;
            let jobs = fixture.jobs();
            assert!(
                jobs.prepare_report(report)
                    .is_none(),
                "update is not reentrant"
            );
            let nested = jobs.take_output(job.id);
            jobs.close(job.id);
            jobs.close(job.id);
            jobs.finish_update(delivery);

            // Then
            assert_eq!(first.as_deref(), Some(b"first\0\xfe".as_slice()));
            assert_eq!(nested.as_deref(), Some(b"nested-\xff".as_slice()));
            assert!(parent_closed(&mut job), "close releases the descriptor at once");
            let jobs = fixture.jobs();
            release_cancelled(jobs, job.id);
            fixture.run_job_phase();
            assert!(
                !fixture
                    .io()
                    .complete_wait(
                        job.pid,
                        job.status
                            .raw()
                    ),
                "cancelled child was forgotten"
            );
        })
        .unwrap();
    }

    /// C job.c:309–315 reuses the same owner's update subscription for successive output batches.
    #[test]
    fn update_delivery_restores_its_subscription_for_the_next_output() {
        run_local(|| async {
            // Given
            let mut fixture = JobFixture::start().unwrap();
            let mut job = registered_job(fixture.jobs(), JobNotifications::OUTPUT);
            let mut updates = Vec::new();

            // When
            for bytes in [b"first".as_slice(), b"second"] {
                let report = output(&mut fixture, &mut job, bytes).await;
                let jobs = fixture.jobs();
                let step = jobs
                    .prepare_report(report)
                    .expect("restored output subscription");
                let delivery = delivered(step);
                updates.push(
                    jobs.take_output(job.id)
                        .unwrap(),
                );
                jobs.finish_update(delivery);
            }

            // Then
            assert_eq!(updates, [b"first".to_vec(), b"second".to_vec()]);
            let jobs = fixture.jobs();
            jobs.close(job.id);
            release_cancelled(jobs, job.id);
        })
        .unwrap();
    }

    /// Lines end at LF with a CR before it dropped; an incomplete last line waits for more output.
    #[test]
    fn lines_are_taken_whole_and_a_partial_line_waits() {
        run_local(|| async {
            // Given
            let mut fixture = JobFixture::start().unwrap();
            let mut job = registered_job(fixture.jobs(), JobNotifications::OUTPUT);
            output(&mut fixture, &mut job, b"one\r\ntwo\n\nthr").await;

            // When
            let first = fixture
                .jobs()
                .take_lines(job.id);
            output(&mut fixture, &mut job, b"ee\n").await;
            let second = fixture
                .jobs()
                .take_lines(job.id);

            // Then
            assert_eq!(first, Some(vec![b"one".to_vec(), b"two".to_vec(), Vec::new()]));
            assert_eq!(second, Some(vec![b"three".to_vec()]));
            assert_eq!(
                fixture
                    .jobs()
                    .take_output(job.id),
                Some(Vec::new())
            );
        })
        .unwrap();
    }

    /// Finishes a subscribed job, observing output and raw status before its single release.
    async fn finish_and_release(fixture: &mut JobFixture, job: &mut RegisteredJob, expected_output: &[u8]) {
        let finished = next_report(fixture).await;
        assert_eq!(finished, JobReport::Finished(job.id));
        let jobs = fixture.jobs();
        let step = jobs
            .prepare_report(finished)
            .expect("ready completion");
        let delivery = delivered(step);
        assert!(matches!(delivery, JobDelivery::Complete { .. }));
        assert_eq!(
            jobs.status(job.id),
            Some(
                job.status
                    .raw()
            )
        );
        assert_eq!(
            jobs.take_output(job.id)
                .as_deref(),
            Some(expected_output)
        );
        assert_eq!(finish_job_complete(jobs, delivery), Some(job.id));
        assert!(
            jobs.prepare_report(finished)
                .is_none(),
            "released jobs cannot complete twice"
        );
        assert!(parent_closed(job), "release closes the descriptor");
        fixture.run_job_phase();
        assert!(
            fixture
                .jobs()
                .take_report()
                .is_none(),
            "the completion task reports once"
        );
    }

    /// C job.c:339–353,358–385: EOF alone cannot complete a job; its later reap supplies the raw status.
    #[test]
    fn completion_waits_for_reaping_when_eof_arrives_first() {
        run_local(|| async {
            let mut fixture = JobFixture::start().unwrap();
            let mut job = registered_job(fixture.jobs(), JobNotifications::COMPLETE);
            let report = output(&mut fixture, &mut job, b"tail\0\xff").await;
            assert!(
                fixture
                    .jobs()
                    .prepare_report(report)
                    .is_none()
            );

            let ended = end_output(&mut fixture, &job).await;
            assert_eq!(ended, JobReport::Ended(job.id));
            let jobs = fixture.jobs();
            assert!(
                jobs.prepare_report(ended)
                    .is_none()
            );
            assert!(
                jobs.get_mut(job.id)
                    .unwrap()
                    .state()
                    == JobState::Closed
            );
            assert_eq!(job_still_running(jobs), 0);
            assert!(!jobs.has_reports(), "EOF alone does not report completion");

            assert!(
                fixture
                    .io()
                    .complete_wait(
                        job.pid,
                        job.status
                            .raw()
                    )
            );
            let reaped = next_report(&mut fixture).await;
            assert_eq!(
                reaped,
                JobReport::Reaped(
                    job.id,
                    job.status
                        .raw()
                )
            );
            let jobs = fixture.jobs();
            assert!(
                jobs.prepare_report(reaped)
                    .is_none()
            );
            assert!(
                jobs.get_mut(job.id)
                    .unwrap()
                    .state()
                    == JobState::Closed
            );
            finish_and_release(&mut fixture, &mut job, b"tail\0\xff").await;
        })
        .unwrap();
    }

    /// A child reaped before EOF is Dead, does not count as running, and still delivers later output before complete.
    #[test]
    fn completion_waits_for_eof_and_delivers_output_after_reaping() {
        run_local(|| async {
            let mut fixture = JobFixture::start().unwrap();
            let mut job = registered_job(fixture.jobs(), JobNotifications::OUTPUT);
            assert!(
                fixture
                    .io()
                    .complete_wait(
                        job.pid,
                        job.status
                            .raw()
                    )
            );
            let reaped = next_report(&mut fixture).await;
            assert_eq!(
                reaped,
                JobReport::Reaped(
                    job.id,
                    job.status
                        .raw()
                )
            );
            let jobs = fixture.jobs();
            assert!(
                jobs.prepare_report(reaped)
                    .is_none()
            );
            assert!(
                jobs.get_mut(job.id)
                    .unwrap()
                    .state()
                    == JobState::Dead
            );
            assert_eq!(job_still_running(jobs), 0);
            assert_eq!(
                job_summaries(jobs)
                    .next()
                    .unwrap()
                    .pid,
                None
            );
            assert!(!jobs.has_reports(), "reaping alone does not report completion");

            let report = output(&mut fixture, &mut job, b"after-reap\0\xff").await;
            assert_eq!(report, JobReport::Output(job.id));
            let jobs = fixture.jobs();
            let step = jobs
                .prepare_report(report)
                .expect("output after reaping is delivered");
            let delivery = delivered(step);
            assert!(matches!(delivery, JobDelivery::Update { .. }));
            jobs.finish_update(delivery);
            let ended = end_output(&mut fixture, &job).await;
            assert_eq!(ended, JobReport::Ended(job.id));
            let jobs = fixture.jobs();
            assert!(
                jobs.prepare_report(ended)
                    .is_none()
            );
            assert!(
                jobs.get_mut(job.id)
                    .unwrap()
                    .state()
                    == JobState::Dead
            );
            finish_and_release(&mut fixture, &mut job, b"after-reap\0\xff").await;
        })
        .unwrap();
    }

    /// Completion may close its own job: finishing releases it, and the queued cancellation cannot release it again.
    #[test]
    fn closing_during_completion_releases_exactly_once() {
        run_local(|| async {
            let mut fixture = JobFixture::start().unwrap();
            let job = registered_job(fixture.jobs(), JobNotifications::COMPLETE);
            let ended = end_output(&mut fixture, &job).await;
            assert!(
                fixture
                    .jobs()
                    .prepare_report(ended)
                    .is_none()
            );
            assert!(
                fixture
                    .io()
                    .complete_wait(
                        job.pid,
                        job.status
                            .raw()
                    )
            );
            let reaped = next_report(&mut fixture).await;
            assert!(
                fixture
                    .jobs()
                    .prepare_report(reaped)
                    .is_none()
            );
            let finished = next_report(&mut fixture).await;
            assert_eq!(finished, JobReport::Finished(job.id));
            let jobs = fixture.jobs();
            let delivery = delivered(
                jobs.prepare_report(finished)
                    .expect("completion delivery"),
            );
            jobs.close(job.id);
            assert_eq!(finish_job_complete(jobs, delivery), Some(job.id));
            let cancelled = jobs
                .take_report()
                .expect("close queued its cancellation");
            assert_eq!(cancelled, JobReport::Cancelled(job.id));
            assert!(
                jobs.prepare_report(cancelled)
                    .is_none(),
                "completion already released the job"
            );
            assert!(
                jobs.take_report()
                    .is_none()
            );
            assert!(jobs.is_empty());
        })
        .unwrap();
    }

    /// A finished job without a completion subscription is released by its Finished report directly.
    #[test]
    fn an_unsubscribed_finished_job_releases_without_delivery() {
        run_local(|| async {
            let mut fixture = JobFixture::start().unwrap();
            let job = registered_job(fixture.jobs(), JobNotifications::default());
            let ended = end_output(&mut fixture, &job).await;
            assert!(
                fixture
                    .jobs()
                    .prepare_report(ended)
                    .is_none()
            );
            assert!(
                fixture
                    .io()
                    .complete_wait(
                        job.pid,
                        job.status
                            .raw()
                    )
            );
            let reaped = next_report(&mut fixture).await;
            assert!(
                fixture
                    .jobs()
                    .prepare_report(reaped)
                    .is_none()
            );
            let finished = next_report(&mut fixture).await;
            assert_eq!(finished, JobReport::Finished(job.id));
            let jobs = fixture.jobs();
            assert_eq!(
                released(
                    jobs.prepare_report(finished)
                        .expect("unsubscribed job releases")
                ),
                job.id
            );
            assert!(jobs.is_empty());
        })
        .unwrap();
    }

    /// Neither end fact nor the session's Finished report publishes until the job pass applies that report.
    #[test]
    fn awaited_completion_takes_unread_output_once_after_both_end_facts() {
        use std::future::Future;

        run_local(|| async {
            let mut fixture = JobFixture::start().unwrap();
            for (reap_first, take_early) in [(false, false), (true, false), (false, true), (true, true)] {
                let mut job = registered_job(fixture.jobs(), JobNotifications::COMPLETE);
                let mut completion = fixture
                    .jobs()
                    .await_completion(job.id)
                    .unwrap();
                let mut context = Context::from_waker(Waker::noop());
                assert!(
                    Pin::new(&mut completion)
                        .poll(&mut context)
                        .is_pending()
                );

                let first = output(&mut fixture, &mut job, b"first\0\xfe").await;
                assert!(
                    fixture
                        .jobs()
                        .prepare_report(first)
                        .is_none()
                );
                if take_early {
                    assert_eq!(
                        fixture
                            .jobs()
                            .take_output(job.id),
                        Some(b"first\0\xfe".to_vec())
                    );
                }
                let second = output(&mut fixture, &mut job, b"last\xff").await;
                assert!(
                    fixture
                        .jobs()
                        .prepare_report(second)
                        .is_none()
                );

                for reap in [reap_first, !reap_first] {
                    let report = if reap {
                        assert!(
                            fixture
                                .io()
                                .complete_wait(
                                    job.pid,
                                    job.status
                                        .raw()
                                )
                        );
                        let reaped = next_report(&mut fixture).await;
                        assert_eq!(
                            reaped,
                            JobReport::Reaped(
                                job.id,
                                job.status
                                    .raw()
                            )
                        );
                        reaped
                    } else {
                        let ended = end_output(&mut fixture, &job).await;
                        assert_eq!(ended, JobReport::Ended(job.id));
                        ended
                    };
                    assert!(
                        fixture
                            .jobs()
                            .prepare_report(report)
                            .is_none()
                    );
                    assert!(
                        Pin::new(&mut completion)
                            .poll(&mut context)
                            .is_pending()
                    );
                }

                let finished = next_report(&mut fixture).await;
                assert_eq!(finished, JobReport::Finished(job.id));
                assert!(
                    Pin::new(&mut completion)
                        .poll(&mut context)
                        .is_pending()
                );
                let jobs = fixture.jobs();
                assert_eq!(
                    released(
                        jobs.prepare_report(finished)
                            .unwrap()
                    ),
                    job.id
                );
                let expected = if take_early {
                    b"last\xff".as_slice()
                } else {
                    b"first\0\xfelast\xff"
                };
                assert_eq!(
                    Pin::new(&mut completion).poll(&mut context),
                    Poll::Ready(Some(JobOutcome::Finished {
                        output: expected.to_vec(),
                        status: job
                            .status
                            .raw(),
                    }))
                );
                assert!(jobs.is_empty());
                assert_eq!(jobs.take_output(job.id), None);
                assert!(
                    jobs.prepare_report(finished)
                        .is_none(),
                    "completion releases only once"
                );
                assert!(parent_closed(&mut job));
                fixture.run_job_phase();
                assert!(
                    !fixture
                        .jobs()
                        .has_reports(),
                    "the session reports completion only once"
                );
            }
        })
        .unwrap();
    }

    /// Unknown IDs and duplicate live waiters are rejected; a dropped waiter may be replaced before cancellation.
    #[test]
    fn a_closed_awaited_job_publishes_cancellation_in_the_job_pass() {
        use std::future::Future;

        run_local(|| async {
            let mut fixture = JobFixture::start().unwrap();
            assert!(
                fixture
                    .jobs()
                    .await_completion(JobId::new(1).unwrap())
                    .is_none()
            );
            let job = registered_job(fixture.jobs(), JobNotifications::COMPLETE);
            let mut completion = fixture
                .jobs()
                .await_completion(job.id)
                .unwrap();
            let mut context = Context::from_waker(Waker::noop());
            assert!(
                Pin::new(&mut completion)
                    .poll(&mut context)
                    .is_pending()
            );
            assert!(
                fixture
                    .jobs()
                    .await_completion(job.id)
                    .is_none()
            );
            drop(completion);
            let mut replacement = fixture
                .jobs()
                .await_completion(job.id)
                .unwrap();
            assert!(
                Pin::new(&mut replacement)
                    .poll(&mut context)
                    .is_pending()
            );

            let jobs = fixture.jobs();
            jobs.close(job.id);
            jobs.close(job.id);
            assert!(
                Pin::new(&mut replacement)
                    .poll(&mut context)
                    .is_pending()
            );
            release_cancelled(jobs, job.id);
            assert_eq!(Pin::new(&mut replacement).poll(&mut context), Poll::Ready(Some(JobOutcome::Cancelled)));
            assert!(jobs.is_empty());
            assert!(
                jobs.await_completion(job.id)
                    .is_none()
            );
        })
        .unwrap();
    }

    /// Awaiting replaces the complete subscription even if its future is later dropped.
    #[test]
    fn dropping_a_completion_releases_the_finished_job_without_delivery() {
        run_local(|| async {
            let mut fixture = JobFixture::start().unwrap();
            let mut job = registered_job(fixture.jobs(), JobNotifications::COMPLETE);
            let completion = fixture
                .jobs()
                .await_completion(job.id)
                .unwrap();
            drop(completion);
            let report = output(&mut fixture, &mut job, b"abandoned").await;
            assert!(
                fixture
                    .jobs()
                    .prepare_report(report)
                    .is_none()
            );
            let ended = end_output(&mut fixture, &job).await;
            assert_eq!(ended, JobReport::Ended(job.id));
            assert!(
                fixture
                    .jobs()
                    .prepare_report(ended)
                    .is_none()
            );
            assert!(
                fixture
                    .io()
                    .complete_wait(
                        job.pid,
                        job.status
                            .raw()
                    )
            );
            let reaped = next_report(&mut fixture).await;
            assert_eq!(
                reaped,
                JobReport::Reaped(
                    job.id,
                    job.status
                        .raw()
                )
            );
            assert!(
                fixture
                    .jobs()
                    .prepare_report(reaped)
                    .is_none()
            );
            let finished = next_report(&mut fixture).await;
            assert_eq!(finished, JobReport::Finished(job.id));
            let jobs = fixture.jobs();
            assert_eq!(
                released(
                    jobs.prepare_report(finished)
                        .unwrap()
                ),
                job.id
            );
            assert!(jobs.is_empty());
            assert!(
                jobs.prepare_report(finished)
                    .is_none()
            );
            assert!(parent_closed(&mut job));
        })
        .unwrap();
    }

    /// C job.c:269–286 frees without complete: a closed or killed job never completes, even when ready, and its later
    /// reports are ignored.
    #[test]
    fn cancellation_and_shutdown_suppress_ready_completion() {
        run_local(|| async {
            let mut fixture = JobFixture::start().unwrap();
            for shutdown in [false, true] {
                // Given
                let job = registered_job(fixture.jobs(), JobNotifications::COMPLETE);
                assert!(
                    fixture
                        .io()
                        .complete_wait(
                            job.pid,
                            job.status
                                .raw()
                        )
                );
                let reaped = next_report(&mut fixture).await;
                assert!(
                    fixture
                        .jobs()
                        .prepare_report(reaped)
                        .is_none()
                );
                let ended = end_output(&mut fixture, &job).await;

                // When
                let jobs = fixture.jobs();
                if shutdown {
                    job_kill_all(jobs);
                    job_kill_all(jobs);
                } else {
                    jobs.close(job.id);
                    jobs.close(job.id);
                }

                // Then
                assert!(
                    jobs.prepare_report(ended)
                        .is_none()
                );
                let finished = jobs
                    .take_report()
                    .expect("ready completion was queued");
                assert_eq!(finished, JobReport::Finished(job.id));
                assert!(
                    jobs.prepare_report(finished)
                        .is_none(),
                    "cancelled jobs never complete"
                );
                release_cancelled(jobs, job.id);
                assert_eq!(jobs.closing(), shutdown);
            }
        })
        .unwrap();
    }

    /// A failed assertion must not leave a stopped child behind.
    struct StoppedChild(Child);

    impl Drop for StoppedChild {
        fn drop(&mut self) {
            let _ = self
                .0
                .kill();
            let _ = self
                .0
                .wait();
        }
    }

    /// Waits for one state change of this test's child without blocking the local runtime.
    async fn child_change(pid: Pid, options: WaitOptions) -> process::WaitStatus {
        time::timeout(Duration::from_secs(2), async {
            loop {
                if let Some((_, status)) = process::waitpid(Some(pid), options | WaitOptions::NOHANG).unwrap() {
                    return status;
                }
                time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .expect("child did not change state")
    }

    /// The stop branch of C job.c:358–372 ignores unknown children and terminal stops, but resumes other job groups.
    #[test]
    fn child_stopped_ignores_unknown_children_and_terminal_stops() {
        use std::os::unix::process::CommandExt;

        use rustix::process::Signal;

        run_local(|| async {
            let mut fixture = JobFixture::start().unwrap();
            let command = "kill -STOP $$; IFS= read -r line; exit 23";
            let mut process = Command::new("/bin/sh");
            process
                .args(["-c", command])
                .process_group(0);
            process
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            let child = process
                .spawn()
                .unwrap();
            let mut child = StoppedChild(child);
            let pid = child
                .0
                .id();
            let os_pid = Pid::from_raw(pid.cast_signed()).unwrap();
            let stopped = child_change(os_pid, WaitOptions::UNTRACED).await;
            let stopped = WaitStatus::from_raw(stopped.as_raw());
            assert_eq!(stopped.stop_signal(), Some(Signal::STOP.as_raw()));

            fixture
                .jobs()
                .child_stopped(pid, stopped);
            let continued = WaitOptions::CONTINUED | WaitOptions::NOHANG;
            assert!(
                process::waitpid(Some(os_pid), continued)
                    .unwrap()
                    .is_none(),
                "unknown child resumed"
            );
            let (id, _stream) =
                register_child(fixture.jobs(), pid, command.as_bytes(), JobNotifications::COMPLETE);
            for signal in [Signal::TTIN, Signal::TTOU] {
                let terminal_stop = WaitStatus::from_raw((signal.as_raw() << 8) | 0x7f);
                fixture
                    .jobs()
                    .child_stopped(pid, terminal_stop);
                assert!(
                    process::waitpid(Some(os_pid), continued)
                        .unwrap()
                        .is_none(),
                    "terminal stop resumed the child: {signal:?}"
                );
            }

            fixture
                .jobs()
                .child_stopped(pid, stopped);
            let resumed = child_change(os_pid, WaitOptions::CONTINUED).await;
            assert!(resumed.continued());
            assert!(
                !fixture
                    .jobs()
                    .has_reports(),
                "stops do not report exit or completion"
            );
            let stdin = child
                .0
                .stdin
                .as_mut()
                .unwrap();
            stdin
                .write_all(b"resume\n")
                .unwrap();
            let status = time::timeout(Duration::from_secs(2), async {
                loop {
                    if let Some(status) = child
                        .0
                        .try_wait()
                        .unwrap()
                    {
                        return WaitStatus::from_raw(status.into_raw());
                    }
                    time::sleep(Duration::from_millis(1)).await;
                }
            })
            .await
            .expect("resumed child did not exit");
            assert_eq!(status.exit_code(), Some(23));
            assert!(
                fixture
                    .io()
                    .complete_wait(pid, status.raw())
            );
            let reaped = next_report(&mut fixture).await;
            assert_eq!(reaped, JobReport::Reaped(id, status.raw()));
            assert!(
                fixture
                    .jobs()
                    .prepare_report(reaped)
                    .is_none()
            );
            fixture
                .jobs()
                .close(id);
            release_cancelled(fixture.jobs(), id);
        })
        .unwrap();
    }
}
