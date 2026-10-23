use std::collections::{HashMap, HashSet};
use std::os::fd::AsRawFd;

use nix::sys::signal::{Signal, kill, killpg};
use nix::unistd::Pid;
use tokio::sync::mpsc;

use super::job::{Job, JobDelivery, JobDrive, JobFlags, JobRelease, JobReleased, JobState};
use super::job_transport::{JobControl, JobDriverEvent};
use crate::kernel::error::bytes::build_bytes;
use crate::kernel::identity::JobId;
use crate::platform::log::LogBytes;
use crate::runtime::{IoResources, QuiesceIntent, ResourceLifecycle};

/// Owned role-turn work targeting a job ID; stale IDs are handled by the registry operations.
pub enum JobRequest {
    Close(JobId),
}

/// Owns all jobs and their insertion-order index for one role, replacing tmux's `all_jobs` list.
/// IDs are never reused; shutdown seals the registry against new launches before requesting closure.
#[derive(Default)]
pub struct JobRegistry {
    next_id: u64,
    jobs: HashMap<JobId, Box<Job>>,
    order: Vec<JobId>,
    complete_in_flight: HashSet<JobId>,
    closing: bool,
}

impl JobRegistry {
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

    /// Matches a transport epoch to its live owner; events for released owners yield `None`.
    fn id_by_source(&self, source: crate::runtime::flow::ResourceEpoch) -> Option<JobId> {
        self.jobs
            .iter()
            .find_map(|(id, job)| (job.source() == source).then_some(*id))
    }

    /// Applies one transport event before taking its owner's update subscription.
    /// A taken subscription suppresses reentrant delivery, but not input appends.
    pub fn prepare_event(&mut self, event: JobDriverEvent) -> Option<JobDelivery> {
        let source = match &event {
            JobDriverEvent::Output {
                source,
                ..
            }
            | JobDriverEvent::WriteProgress {
                source,
                ..
            }
            | JobDriverEvent::Terminal {
                source,
                ..
            } => *source,
        };
        let id = self.id_by_source(source)?;
        let job = self
            .get_mut(id)
            .expect("indexed job disappeared before event dispatch");
        if matches!(job.release(), Some(JobRelease::Close)) {
            if let JobDriverEvent::Terminal {
                cause,
                ..
            } = event
            {
                job.set_terminal(Some(cause));
            }
            return None;
        }
        match event {
            JobDriverEvent::Output {
                bytes,
                ..
            } => {
                job.input_mut()
                    .extend_from_slice(&bytes);
                job.notifications_mut()
                    .update
                    .take()?;
                Some(JobDelivery::Update {
                    job: id,
                    owner: job.owner(),
                })
            }
            JobDriverEvent::WriteProgress {
                ..
            } => None,
            JobDriverEvent::Terminal {
                cause,
                ..
            } => {
                job.set_terminal(Some(cause));
                job.set_state(JobState::Closed);
                None
            }
        }
    }

    /// Restores a reusable subscription only to its same surviving, uncancelled owner.
    /// Job IDs are never reused; owner matching also keeps the delivery's address explicit.
    pub fn finish_update(&mut self, delivery: JobDelivery) {
        let JobDelivery::Update {
            job: id,
            owner,
        } = delivery
        else {
            unreachable!("update finish requires an update delivery");
        };
        let Some(job) = self.get_mut(id) else {
            return;
        };
        if job.owner() == owner
            && job
                .release()
                .is_none()
        {
            job.notifications_mut()
                .update = Some(());
        }
    }

    /// Takes a pending completion after the drive turn has checked task join, terminal I/O and reap.
    /// The subscription records pending work; the in-flight set blocks reentrant finalization.
    fn prepare_complete(&mut self, id: JobId) -> Option<JobDelivery> {
        let job = self.get_mut(id)?;
        job.notifications_mut()
            .complete
            .take()?;
        let delivery = JobDelivery::Complete {
            job: id,
            owner: job.owner(),
        };
        self.complete_in_flight
            .insert(id);
        Some(delivery)
    }

    /// Ends one-shot delivery and rechecks its owner before the caller quiesces the transport.
    /// Cancellation during completion stays recorded and does not restore the callback.
    fn finish_complete(&mut self, delivery: JobDelivery) -> bool {
        let JobDelivery::Complete {
            job: id,
            owner,
        } = delivery
        else {
            unreachable!("completion finish requires a complete delivery");
        };
        self.complete_in_flight
            .remove(&id);
        self.get_mut(id)
            .is_some_and(|job| job.owner() == owner)
    }

    /// Finds an unreaped job by child PID; unknown or already-reaped children yield `None`.
    fn id_by_pid(&self, pid: Pid) -> Option<JobId> {
        self.jobs
            .iter()
            .find_map(|(id, job)| (job.pid() == Some(pid)).then_some(*id))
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

    /// Registry jobs and their pending input.
    #[cfg(soma_internal_resource_probe)]
    pub const CENSUS_FAMILY: crate::runtime::census::OwnerFamily =
        crate::runtime::census::OwnerFamily::new("job");

    /// Report the bytes jobs still hold. Descriptors, tasks and leases belong
    /// to the resource table; a job only owns the input it has not handed to
    /// its transport yet.
    #[cfg(soma_internal_resource_probe)]
    pub fn census(&self, census: &mut crate::runtime::census::ResourceCensus) {
        for job in self.iter() {
            let (bytes, storage) = job.input_payload();
            census.add_payload(bytes, storage);
        }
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

    /// Requests cancellation, porting `job_free()` to deferred transport closure.
    /// A live child receives SIGTERM before the transport receives Close; repeat or stale requests
    /// do nothing further. Registry removal after quiescence performs the final `Drop`.
    pub(crate) fn close(&mut self, id: JobId) {
        let Some(job) = self.get_mut(id) else {
            return;
        };
        crate::log_debug!("free job {:p}: {}", job as *const Job, LogBytes::new(job.command()));
        if job
            .release()
            .is_some()
        {
            return;
        }
        job.set_release(Some(JobRelease::Close));
        if let Some(pid) = job.pid() {
            let _ = kill(pid, Signal::SIGTERM);
        }
        let _ = job
            .control()
            .send(JobControl::Close);
    }

    /// Reads the raw wait status, as `job_get_status()` does; it is zero until reaping.
    /// Returns `None` for a removed or unknown job.
    pub fn status(&self, id: JobId) -> Option<i32> {
        self.jobs
            .get(&id)
            .map(|job| job.status())
    }

    /// Transfers all buffered raw output to the caller, leaving an empty buffer.
    /// Returns `None` for a removed or unknown job.
    pub fn take_output(&mut self, id: JobId) -> Option<Vec<u8>> {
        self.get_mut(id)
            .map(|job| job.take_input())
    }

    /// Drains complete LF-delimited output lines, removing a CR immediately before each LF.
    /// Leaves an incomplete tail buffered; no complete lines yields an empty vector,
    /// while a removed or unknown job yields `None`.
    pub fn take_lines(&mut self, id: JobId) -> Option<Vec<Vec<u8>>> {
        let input = self
            .get_mut(id)?
            .input_mut();
        let mut lines = Vec::new();
        let mut consumed = 0;
        for (index, byte) in input
            .iter()
            .enumerate()
        {
            if *byte == b'\n' {
                let mut line = input[consumed..index].to_vec();
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                lines.push(line);
                consumed = index + 1;
            }
        }
        input.drain(..consumed);
        Some(lines)
    }

    /// Copies raw input into the bounded transport queue without waiting for capacity.
    /// Full or closed queues return the copied bytes; a closing or stale job is closed.
    pub fn write(
        &mut self,
        id: JobId,
        bytes: &[u8],
    ) -> std::result::Result<(), mpsc::error::TrySendError<Vec<u8>>> {
        let bytes = bytes.to_vec();
        let Some(job) = self.get_mut(id) else {
            return Err(mpsc::error::TrySendError::Closed(bytes));
        };
        if job
            .release()
            .is_some()
        {
            return Err(mpsc::error::TrySendError::Closed(bytes));
        }
        job.output()
            .try_send(bytes)
    }
}

/// Port of `job_check_died()`: records a child's raw wait status without invoking callbacks.
/// Unknown children and terminal-input/output stops are ignored; other stopped process groups
/// receive SIGCONT. Completion is deferred until the drive turn also observes terminal I/O.
pub fn job_check_died(jobs: &mut JobRegistry, pid: i32, status: i32) {
    let pid = Pid::from_raw(pid);
    let Some(id) = jobs.id_by_pid(pid) else {
        return;
    };
    let Some(job) = jobs.get_mut(id) else {
        return;
    };
    if status & 0xff == 0x7f {
        if matches!(Signal::try_from((status & 0xff00) >> 8), Ok(Signal::SIGTTIN | Signal::SIGTTOU)) {
            return;
        }
        let _ = killpg(pid, Signal::SIGCONT);
        return;
    }
    crate::log_debug!("job died {:p}: {}, pid {pid}", job, LogBytes::new(job.command()));
    job.set_status(status);
    job.set_child_reaped(true);
    job.set_pid(None);
    if job
        .terminal()
        .is_some()
    {
        job.set_state(JobState::Closed);
    } else {
        job.set_state(JobState::Dead);
    }
}

/// Port of `job_kill_all()`, sealing this registry before requesting each job's cancellation.
/// Release stays deferred until transport quiescence; subsequent launches return `None`.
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

/// Port of `job_print_summary()`: emits raw command bytes and fd/PID/wait status in registry order.
/// A nonzero `blank` emits one leading empty line only when jobs exist; unavailable fd/PID use -1.
pub fn job_print_summary(
    jobs: &JobRegistry,
    resources: &IoResources,
    mut blank: i32,
    mut print: impl FnMut(&[u8]),
) {
    for (number, job) in jobs
        .iter()
        .enumerate()
    {
        if blank != 0 {
            print(b"");
            blank = 0;
        }
        let descriptor = resources
            .descriptor(job.resource())
            .map_or(-1, |fd| fd.as_raw_fd());
        let pid = job
            .pid()
            .map_or(-1, Pid::as_raw);
        let status = job.status();
        let line = build_bytes(|message| {
            write!(message, "Job {number}: ");
            message.bytes(
                job.command()
                    .as_slice(),
            );
            write!(message, " [fd={descriptor}, pid={pid}, status={status}]");
        });
        print(&line);
    }
}

/// Applies one queued close request; stale targets are ignored.
pub fn apply_job_request(jobs: &mut JobRegistry, request: JobRequest) {
    match request {
        JobRequest::Close(id) => jobs.close(id),
    }
}

/// Waits for task join before cancellation or normal completion.
/// Ports the finalization parts of `job_check_died()` and `job_error_callback()`.
/// Normal completion requires terminal I/O and child reaping; its delivery precedes quiescence.
/// The caller dispatches business logic unborrowed, then explicitly finishes completion.
/// Stale IDs are ignored.
pub fn drive_job(jobs: &mut JobRegistry, resources: &mut IoResources, id: JobId) -> Option<JobDrive> {
    if jobs
        .complete_in_flight
        .contains(&id)
    {
        return None;
    }
    let (source, resource, release, ready) = {
        let job = jobs.get_mut(id)?;
        (
            job.source(),
            job.resource(),
            job.release()
                .is_some(),
            job.terminal()
                .is_some()
                && job.child_reaped(),
        )
    };
    if resources.has_task(source) {
        return None;
    }
    if release {
        if matches!(resources.lifecycle(resource), Ok(ResourceLifecycle::Active)) {
            let _ = resources.begin_quiesce(resource, QuiesceIntent::Close);
        }
        if resources
            .finish_quiesce(resource)
            .is_ok()
        {
            return finalize_job(jobs, id).map(JobDrive::Released);
        }
        return None;
    }
    if !ready {
        return None;
    }
    if let Some(delivery) = jobs.prepare_complete(id) {
        return Some(JobDrive::Complete(delivery));
    }
    quiesce_job(jobs, resources, id, resource).map(JobDrive::Released)
}

/// Rechecks a delivered completion before closing its transport and returning the independent release fact.
pub fn finish_job_complete(
    jobs: &mut JobRegistry,
    resources: &mut IoResources,
    delivery: JobDelivery,
) -> Option<JobReleased> {
    let JobDelivery::Complete {
        job: id,
        ..
    } = delivery
    else {
        unreachable!("completion finish requires a complete delivery");
    };
    if !jobs.finish_complete(delivery) {
        return None;
    }
    let resource = jobs
        .get_mut(id)?
        .resource();
    quiesce_job(jobs, resources, id, resource)
}

/// Closes an already joined transport before detaching its owner; pending leases defer release.
fn quiesce_job(
    jobs: &mut JobRegistry,
    resources: &mut IoResources,
    id: JobId,
    resource: crate::runtime::identity::ResourceId,
) -> Option<JobReleased> {
    let _ = resources.begin_quiesce(resource, QuiesceIntent::Close);
    if resources
        .finish_quiesce(resource)
        .is_ok()
    {
        return finalize_job(jobs, id);
    }
    None
}

/// Detaches and destroys a quiesced job before returning its owner release responsibility.
/// Removing an already-absent ID produces no release fact.
fn finalize_job(jobs: &mut JobRegistry, id: JobId) -> Option<JobReleased> {
    let job = jobs.remove(id)?;
    let owner = job.owner();
    drop(job);
    Some(JobReleased::new(owner))
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::io::{self, Read};
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Command, Stdio};
    use std::rc::Rc;
    use std::time::Duration;

    use bstr::BString;
    use tokio::sync::{oneshot, watch};

    use super::*;
    use crate::app::core::test_support::test_core;
    use crate::app::driver::{RoleDriver, run_role};
    use crate::process::job::{JobInit, JobNotifications, JobOwner};
    use crate::runtime::flow::{
        IoFailure, IoTaskExit, ResourceEpoch, ResourceFlowProducer, TerminalCause, TransitBytes,
    };
    use crate::runtime::identity::ResourceId;
    use crate::runtime::{IoTaskKind, StreamTerminalCause, TaskMetadata, UnregisteredResource, channel};
    use crate::server::ServerIo;

    /// Real child, indexed job and socket root; tests inject only the ordered driver events.
    struct RegisteredJob {
        id: JobId,
        source: ResourceEpoch,
        resource: ResourceId,
        pid: i32,
        status: i32,
        peer: UnixStream,
    }

    /// Keeps event delivery separate from reaping so either completion ordering is reproducible.
    fn registered_job(io: &mut ServerIo<'_>, notifications: JobNotifications) -> RegisteredJob {
        let io = io.process_io();
        let id = io
            .jobs_mut()
            .next_id()
            .unwrap();
        let (descriptor, peer) = UnixStream::pair().unwrap();
        descriptor
            .set_nonblocking(true)
            .unwrap();
        peer.set_nonblocking(true)
            .unwrap();
        let resources = io
            .io()
            .resources_mut();
        let resource = resources
            .try_register(UnregisteredResource::fd(OwnedFd::from(descriptor)))
            .unwrap();
        let source = resources
            .source(resource)
            .unwrap();
        let mut child = Command::new("/bin/sh")
            .args(["-c", "exit 7"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let pid = Pid::from_raw(i32::try_from(child.id()).unwrap());
        let status = child
            .wait()
            .unwrap()
            .into_raw();
        let (output, _output) = channel::bounded(1);
        let (control, _control) = watch::channel(JobControl::Running);
        io.jobs_mut()
            .insert(Box::new(Job::new(JobInit {
                id,
                owner: JobOwner::Detached,
                flags: JobFlags::empty(),
                command: BString::from(b"exit 7"),
                pid: Some(pid),
                notifications,
                resource,
                source,
                output,
                control,
            })));
        RegisteredJob {
            id,
            source,
            resource,
            pid: pid.as_raw(),
            status,
            peer,
        }
    }

    fn dispatch_job_event(io: &mut ServerIo<'_>, event: JobDriverEvent) {
        assert!(
            io.process_io()
                .jobs_mut()
                .prepare_event(event)
                .is_none(),
            "unexpected update delivery"
        );
    }

    fn drive_job(io: &mut ServerIo<'_>, id: JobId) -> Option<JobDrive> {
        let (jobs, resources) = io
            .process_io()
            .jobs_and_resources();
        super::drive_job(jobs, resources, id)
    }

    fn released(step: JobDrive) -> JobReleased {
        let JobDrive::Released(released) = step else {
            panic!("expected release without completion")
        };
        released
    }

    /// C job.c:309–315 exposes buffered input to update, allowing its owner to close the job reentrantly.
    #[test]
    fn update_sees_input_before_reentrant_output_and_close() {
        run_role(|| async {
            let mut driver = RoleDriver::start(test_core()).unwrap();
            let updates = Rc::new(RefCell::new(Vec::new()));
            let job = registered_job(&mut driver.io_context(), JobNotifications::OUTPUT);
            let mut io = driver.io_context();
            job_check_died(
                io.process_io()
                    .jobs_mut(),
                job.pid,
                job.status,
            );
            let delivery = io
                .process_io()
                .jobs_mut()
                .prepare_event(JobDriverEvent::Output {
                    source: job.source,
                    bytes: TransitBytes::hold(b"first\0\xfe".to_vec()),
                })
                .expect("subscribed output delivery");
            let JobDelivery::Update {
                job: id,
                ..
            } = delivery
            else {
                panic!("output delivery")
            };
            {
                updates
                    .borrow_mut()
                    .push(
                        io.process_io()
                            .jobs_mut()
                            .take_output(id)
                            .unwrap(),
                    );
                let source = io
                    .process_io()
                    .jobs()
                    .jobs[&id]
                    .source();
                dispatch_job_event(
                    &mut io,
                    JobDriverEvent::Output {
                        source,
                        bytes: TransitBytes::hold(b"nested-\xff".to_vec()),
                    },
                );
                assert_eq!(
                    io.process_io()
                        .jobs_mut()
                        .take_output(id)
                        .unwrap(),
                    b"nested-\xff"
                );
                io.process_io()
                    .jobs_mut()
                    .close(id);
                io.process_io()
                    .jobs_mut()
                    .close(id);
            }
            io.process_io()
                .jobs_mut()
                .finish_update(delivery);
            dispatch_job_event(
                &mut io,
                JobDriverEvent::Output {
                    source: job.source,
                    bytes: TransitBytes::hold(b"after-close".to_vec()),
                },
            );
            assert_eq!(*updates.borrow(), [b"first\0\xfe".to_vec()]);
            let jobs = io
                .process_io()
                .jobs_mut();
            assert!(
                jobs.take_output(job.id)
                    .unwrap()
                    .is_empty()
            );
            let released = released(drive_job(&mut io, job.id).expect("cancelled job releases once"));
            assert_eq!(released.owner(), JobOwner::Detached);
            assert!(drive_job(&mut io, job.id).is_none());
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    /// C job.c:309–315 reuses the same owner's update subscription for successive output batches.
    #[test]
    fn update_delivery_restores_its_subscription_for_the_next_output() {
        run_role(|| async {
            let mut driver = RoleDriver::start(test_core()).unwrap();
            let updates = Rc::new(RefCell::new(Vec::new()));
            let job = registered_job(&mut driver.io_context(), JobNotifications::OUTPUT);
            let mut io = driver.io_context();
            let delivery = io
                .process_io()
                .jobs_mut()
                .prepare_event(JobDriverEvent::Output {
                    source: job.source,
                    bytes: TransitBytes::hold(b"first".to_vec()),
                })
                .expect("buffered output takes its subscription");
            let JobDelivery::Update {
                job: id,
                owner,
            } = delivery
            else {
                panic!("output must prepare an update delivery");
            };
            assert_eq!(id, job.id);
            assert_eq!(owner, JobOwner::Detached);
            let jobs = io
                .process_io()
                .jobs_mut();
            let pending = jobs
                .get_mut(id)
                .unwrap()
                .notifications_mut();
            assert!(
                pending
                    .update
                    .is_none()
            );
            updates
                .borrow_mut()
                .push(
                    io.process_io()
                        .jobs_mut()
                        .take_output(id)
                        .unwrap(),
                );
            io.process_io()
                .jobs_mut()
                .finish_update(delivery);
            let delivery = io
                .process_io()
                .jobs_mut()
                .prepare_event(JobDriverEvent::Output {
                    source: job.source,
                    bytes: TransitBytes::hold(b"second".to_vec()),
                })
                .expect("restored output subscription");
            updates
                .borrow_mut()
                .push(
                    io.process_io()
                        .jobs_mut()
                        .take_output(id)
                        .unwrap(),
                );
            io.process_io()
                .jobs_mut()
                .finish_update(delivery);
            assert_eq!(*updates.borrow(), [b"first".to_vec(), b"second".to_vec()]);
            let jobs = io
                .process_io()
                .jobs_mut();
            let pending = jobs
                .get_mut(id)
                .unwrap()
                .notifications_mut();
            assert!(
                pending
                    .update
                    .is_some()
            );
            job_check_died(
                io.process_io()
                    .jobs_mut(),
                job.pid,
                job.status,
            );
            io.process_io()
                .jobs_mut()
                .close(id);
            let released = released(drive_job(&mut io, id).expect("cancelled owner releases once"));
            assert_eq!(released.owner(), owner);
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    /// C job.c:339–353,358–385 keeps input/status alive through complete; Rust finishes delivery before release.
    #[test]
    fn complete_delivery_keeps_the_job_alive_until_explicit_finish() {
        run_role(|| async {
            let mut driver = RoleDriver::start(test_core()).unwrap();
            for close_during_complete in [false, true] {
                let completions = Rc::new(Cell::new(0));
                let completed = Rc::clone(&completions);
                let complete = move |id, io: &mut ServerIo<'_>| {
                    assert!(
                        io.process_io()
                            .jobs()
                            .complete_in_flight
                            .contains(&id)
                    );
                    assert!(
                        io.process_io()
                            .jobs_mut()
                            .prepare_complete(id)
                            .is_none()
                    );
                    assert_eq!(
                        io.process_io()
                            .jobs()
                            .status(id),
                        Some(7 << 8)
                    );
                    assert_eq!(
                        io.process_io()
                            .jobs_mut()
                            .take_output(id)
                            .unwrap(),
                        b"tail\0\xff"
                    );
                    if close_during_complete {
                        io.process_io()
                            .jobs_mut()
                            .close(id);
                    }
                    assert!(drive_job(io, id).is_none(), "in-flight completion cannot release its owner");
                    let resource = io
                        .process_io()
                        .jobs()
                        .jobs[&id]
                        .resource();
                    assert_eq!(
                        io.io()
                            .resources()
                            .lifecycle(resource)
                            .unwrap(),
                        ResourceLifecycle::Active
                    );
                    completed.set(completed.get() + 1);
                };
                let mut job = registered_job(&mut driver.io_context(), JobNotifications::COMPLETE);
                let mut io = driver.io_context();
                dispatch_job_event(
                    &mut io,
                    JobDriverEvent::Output {
                        source: job.source,
                        bytes: TransitBytes::hold(b"tail\0\xff".to_vec()),
                    },
                );
                job_check_died(
                    io.process_io()
                        .jobs_mut(),
                    job.pid,
                    job.status,
                );
                dispatch_job_event(
                    &mut io,
                    JobDriverEvent::Terminal {
                        source: job.source,
                        cause: StreamTerminalCause::Eof,
                    },
                );
                let jobs = io
                    .process_io()
                    .jobs_mut();
                let delivery = jobs
                    .prepare_complete(job.id)
                    .unwrap();
                let JobDelivery::Complete {
                    job: id,
                    owner,
                } = delivery
                else {
                    panic!("ready completion must prepare a complete delivery");
                };
                assert_eq!(id, job.id);
                assert_eq!(owner, JobOwner::Detached);
                let jobs = io
                    .process_io()
                    .jobs_mut();
                let pending = jobs
                    .get_mut(id)
                    .unwrap()
                    .notifications_mut();
                assert!(
                    pending
                        .complete
                        .is_none()
                );
                assert_eq!(completions.get(), 0, "preparation must not invoke completion");
                complete(id, &mut io);
                assert_eq!(completions.get(), 1);
                assert!(
                    io.process_io()
                        .jobs_mut()
                        .finish_complete(delivery)
                );
                assert!(
                    !io.process_io()
                        .jobs()
                        .complete_in_flight
                        .contains(&id)
                );
                assert!(
                    io.process_io()
                        .jobs_mut()
                        .prepare_complete(id)
                        .is_none(),
                    "completion is one-shot"
                );
                assert_eq!(
                    io.io()
                        .resources()
                        .lifecycle(job.resource)
                        .unwrap(),
                    ResourceLifecycle::Active
                );
                let released = released(drive_job(&mut io, id).expect("finished completion releases once"));
                assert_eq!(released.owner(), owner);
                assert_eq!(
                    job.peer
                        .read(&mut [0])
                        .unwrap(),
                    0
                );
                assert!(drive_job(&mut io, id).is_none());
                assert_eq!(completions.get(), 1);
            }
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    /// C job.c:339–353,358–385 completes once after both EOF/error and reap, before freeing the job.
    #[test]
    fn completion_precedes_resource_close_in_both_reap_orders() {
        run_role(|| async {
            let mut driver = RoleDriver::start(test_core()).unwrap();
            for terminal_first in [false, true] {
                for cause in [
                    StreamTerminalCause::Eof,
                    StreamTerminalCause::Failed(IoFailure::from_parts(io::ErrorKind::BrokenPipe, Some(32))),
                ] {
                    let trace = Rc::new(RefCell::new(Vec::new()));
                    let completed = Rc::clone(&trace);
                    let complete = move |id, io: &mut ServerIo<'_>| {
                        let job = &io
                            .process_io()
                            .jobs()
                            .jobs[&id];
                        let resource = job.resource();
                        assert_eq!(
                            io.io()
                                .resources()
                                .lifecycle(resource)
                                .unwrap(),
                            ResourceLifecycle::Active
                        );
                        assert_eq!(
                            io.process_io()
                                .jobs()
                                .status(id),
                            Some(7 << 8)
                        );
                        assert_eq!(
                            io.process_io()
                                .jobs_mut()
                                .take_output(id)
                                .unwrap(),
                            b"tail\0\xff"
                        );
                        completed
                            .borrow_mut()
                            .push("complete");
                    };
                    let mut job = registered_job(&mut driver.io_context(), JobNotifications::COMPLETE);
                    let mut context = driver.io_context();
                    let io = context.io();
                    let lease = io
                        .resources()
                        .try_lease_pollable(job.resource)
                        .unwrap();
                    let source = job.source;
                    let producer = ResourceFlowProducer::new(source, io.data_entry());
                    let (release_task, task_released) = oneshot::channel();
                    driver
                        .try_spawn_io_task(TaskMetadata::new(job.source, IoTaskKind::Pollable), async move {
                            let _lease = lease;
                            task_released
                                .await
                                .unwrap();
                            IoTaskExit::new(source, producer.write_fence(TerminalCause::Drained))
                        })
                        .unwrap_or_else(|_| panic!("tracked job task admission"));
                    let mut io = driver.io_context();
                    dispatch_job_event(
                        &mut io,
                        JobDriverEvent::Output {
                            source: job.source,
                            bytes: TransitBytes::hold(b"tail\0\xff".to_vec()),
                        },
                    );
                    if terminal_first {
                        dispatch_job_event(
                            &mut io,
                            JobDriverEvent::Terminal {
                                source: job.source,
                                cause,
                            },
                        );
                    } else {
                        job_check_died(
                            io.process_io()
                                .jobs_mut(),
                            job.pid,
                            job.status,
                        );
                    }
                    assert!(drive_job(&mut io, job.id).is_none());
                    assert!(
                        trace
                            .borrow()
                            .is_empty()
                    );
                    if terminal_first {
                        job_check_died(
                            io.process_io()
                                .jobs_mut(),
                            job.pid,
                            job.status,
                        );
                    } else {
                        dispatch_job_event(
                            &mut io,
                            JobDriverEvent::Terminal {
                                source: job.source,
                                cause,
                            },
                        );
                    }

                    assert!(drive_job(&mut io, job.id).is_none(), "completion must wait for task join");
                    assert!(
                        trace
                            .borrow()
                            .is_empty()
                    );
                    release_task
                        .send(())
                        .unwrap();
                    tokio::time::timeout(Duration::from_secs(3), async {
                        while {
                            let mut io = driver.io_context();
                            io.io()
                                .resources()
                                .has_task(job.source)
                        } {
                            // Waiting alone can observe the child's pending signal without polling its job task.
                            tokio::task::yield_now().await;
                            driver
                                .dispatch_signal_turn(|_, _| {})
                                .unwrap();
                            driver
                                .dispatch_io_turn()
                                .unwrap();
                        }
                    })
                    .await
                    .expect("job task join");
                    let mut io = driver.io_context();
                    let JobDrive::Complete(delivery) = drive_job(&mut io, job.id).expect("ready completion")
                    else {
                        panic!("completion must precede release");
                    };
                    complete(job.id, &mut io);
                    let (jobs, resources) = io
                        .process_io()
                        .jobs_and_resources();
                    let released = finish_job_complete(jobs, resources, delivery).expect("ready job release");
                    assert!(
                        io.io()
                            .resources()
                            .descriptor(job.resource)
                            .is_err()
                    );
                    assert_eq!(
                        job.peer
                            .read(&mut [0])
                            .unwrap(),
                        0,
                        "quiesce must close the actual socket"
                    );
                    trace
                        .borrow_mut()
                        .push("quiesced");
                    assert_eq!(released.owner(), JobOwner::Detached);
                    assert!(
                        !io.process_io()
                            .jobs()
                            .ids()
                            .contains(&job.id)
                    );
                    trace
                        .borrow_mut()
                        .push("release");
                    job_check_died(
                        io.process_io()
                            .jobs_mut(),
                        job.pid,
                        job.status,
                    );
                    dispatch_job_event(
                        &mut io,
                        JobDriverEvent::Terminal {
                            source: job.source,
                            cause,
                        },
                    );
                    assert!(drive_job(&mut io, job.id).is_none());
                    assert_eq!(*trace.borrow(), ["complete", "quiesced", "release"]);
                }
            }
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    /// C job.c:269–286 frees without complete; Rust shutdown cancellation also suppresses job.c:339/358 completion.
    #[test]
    fn cancellation_and_shutdown_suppress_ready_completion_and_stale_events() {
        run_role(|| async {
            let mut driver = RoleDriver::start(test_core()).unwrap();
            for shutdown in [false, true] {
                let completions = Rc::new(Cell::new(0));
                let job = registered_job(&mut driver.io_context(), JobNotifications::COMPLETE);
                let mut io = driver.io_context();
                job_check_died(
                    io.process_io()
                        .jobs_mut(),
                    job.pid,
                    job.status,
                );
                dispatch_job_event(
                    &mut io,
                    JobDriverEvent::Terminal {
                        source: job.source,
                        cause: StreamTerminalCause::Failed(IoFailure::from_parts(
                            io::ErrorKind::BrokenPipe,
                            Some(32),
                        )),
                    },
                );
                if shutdown {
                    job_kill_all(
                        io.process_io()
                            .jobs_mut(),
                    );
                    job_kill_all(
                        io.process_io()
                            .jobs_mut(),
                    );
                    assert!(
                        io.process_io()
                            .jobs()
                            .closing
                    );
                } else {
                    io.process_io()
                        .jobs_mut()
                        .close(job.id);
                    io.process_io()
                        .jobs_mut()
                        .close(job.id);
                }
                let step = drive_job(&mut io, job.id).expect("cancelled owner releases once");
                if matches!(step, JobDrive::Complete(_)) {
                    completions.set(completions.get() + 1);
                }
                let released = released(step);
                assert_eq!(released.owner(), JobOwner::Detached);
                dispatch_job_event(
                    &mut io,
                    JobDriverEvent::Terminal {
                        source: job.source,
                        cause: StreamTerminalCause::Cancelled,
                    },
                );
                assert!(drive_job(&mut io, job.id).is_none());
                assert_eq!(completions.get(), 0);
            }
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }
}
