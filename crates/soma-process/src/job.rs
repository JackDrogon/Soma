use std::mem;

use bitflags::bitflags;
use bstr::BString;
use rustix::process::Pid;
use soma_kernel::identity::JobId;
use soma_kernel::model_key::{FormatJobKey, IfShellKey, RunShellKey};
use soma_platform::log::log_bytes::LogBytes;
use soma_runtime::flow;
use soma_runtime::identity::ResourceId;
use soma_runtime::io_terminal::StreamTerminalCause;
use tokio::sync::watch;

use super::job_transport::{JobControl, JobOutputSender};

/// Registry-owned background process, mirroring tmux's `struct job`.
/// Owns notification subscriptions and unread output; the resource table owns its descriptor and task.
/// Normal completion waits for both child reaping and terminal I/O, then releases the job once.
pub struct Job {
    id: JobId,
    owner: JobOwner,
    state: JobState,
    flags: JobFlags,
    command: BString,
    pid: Option<Pid>,
    status: i32,
    notifications: JobNotifications,
    resource: ResourceId,
    source: flow::write_protocol::ResourceEpoch,
    output: JobOutputSender,
    control: watch::Sender<JobControl>,
    input: Vec<u8>,
    terminal: Option<StreamTerminalCause>,
    child_reaped: bool,
    release: Option<JobRelease>,
}

/// Caller-supplied identity, subscriptions and transport for a newly running job.
pub struct JobInit {
    /// Unique role-local identity reserved by the job registry before insertion.
    pub id: JobId,
    /// Context state to receive notifications and the eventual explicit release.
    pub owner: JobOwner,
    /// Launch and shutdown policies retained by the registered job.
    pub flags: JobFlags,
    /// Original command bytes retained for logging and job summaries.
    pub command: BString,
    /// Spawned child's PID, absent when no unreaped child is tracked.
    pub pid: Option<Pid>,
    /// Output-update and completion subscriptions consumed during synchronous delivery.
    pub notifications: JobNotifications,
    /// Resource-table identity of the admitted stream or PTY endpoint.
    pub resource: ResourceId,
    /// Endpoint epoch used to associate transport events with this job.
    pub source: flow::write_protocol::ResourceEpoch,
    /// Bounded outbound route for bytes to write to the child's input.
    pub output: JobOutputSender,
    /// Watch sender used to request cancellation of the transport task.
    pub control: watch::Sender<JobControl>,
}

impl Job {
    /// Starts a running job with no buffered output, terminal cause or release request.
    pub(crate) fn new(init: JobInit) -> Self {
        Self {
            id: init.id,
            owner: init.owner,
            state: JobState::Running,
            flags: init.flags,
            command: init.command,
            pid: init.pid,
            status: 0,
            notifications: init.notifications,
            resource: init.resource,
            source: init.source,
            output: init.output,
            control: init.control,
            input: Vec::new(),
            terminal: None,
            child_reaped: false,
            release: None,
        }
    }

    /// Returns the registry identity reserved for this job.
    pub(crate) fn id(&self) -> JobId {
        self.id
    }

    /// Returns the context owner addressed by job notifications.
    pub(crate) fn owner(&self) -> JobOwner {
        self.owner
    }

    /// Returns the scheduling state independently of transport completion.
    pub(super) fn state(&self) -> JobState {
        self.state
    }

    /// Replaces the scheduling state after transport or child progress.
    pub(super) fn set_state(&mut self, state: JobState) {
        self.state = state;
    }

    /// Returns the launch and shutdown policy flags.
    pub(crate) fn flags(&self) -> JobFlags {
        self.flags
    }

    /// Borrows the original raw command bytes for logs and summaries.
    pub(crate) fn command(&self) -> &BString {
        &self.command
    }

    /// Returns the child PID until it has been reaped.
    pub(crate) fn pid(&self) -> Option<Pid> {
        self.pid
    }

    /// Replaces the tracked child PID after reaping.
    pub(crate) fn set_pid(&mut self, pid: Option<Pid>) {
        self.pid = pid;
    }

    /// Returns the child's raw wait status.
    pub(crate) fn status(&self) -> i32 {
        self.status
    }

    /// Records the child's raw wait status.
    pub(crate) fn set_status(&mut self, status: i32) {
        self.status = status;
    }

    /// Borrows notification subscriptions for delivery and restoration.
    pub(crate) fn notifications_mut(&mut self) -> &mut JobNotifications {
        &mut self.notifications
    }

    /// Returns the transport resource identity.
    pub(crate) fn resource(&self) -> ResourceId {
        self.resource
    }

    /// Returns the epoch used to match transport events to this job.
    pub(crate) fn source(&self) -> flow::write_protocol::ResourceEpoch {
        self.source
    }

    /// Borrows the transport's outbound byte queue.
    pub(crate) fn output(&self) -> &JobOutputSender {
        &self.output
    }

    /// Borrows the transport control sender for cancellation.
    pub(crate) fn control(&self) -> &watch::Sender<JobControl> {
        &self.control
    }

    /// Unread output still held by this job, as (bytes, backing capacity) for the resource census.
    #[cfg(soma_internal_resource_probe)]
    pub(crate) fn input_payload(&self) -> (usize, usize) {
        (
            self.input
                .len(),
            self.input
                .capacity(),
        )
    }

    /// Borrows unread output for appending and line draining.
    pub(crate) fn input_mut(&mut self) -> &mut Vec<u8> {
        &mut self.input
    }

    /// Transfers unread output while leaving an empty buffer.
    pub(crate) fn take_input(&mut self) -> Vec<u8> {
        mem::take(&mut self.input)
    }

    /// Returns the transport's terminal cause when one has arrived.
    pub(crate) fn terminal(&self) -> Option<StreamTerminalCause> {
        self.terminal
    }

    /// Records the transport's terminal cause.
    pub(crate) fn set_terminal(&mut self, terminal: Option<StreamTerminalCause>) {
        self.terminal = terminal;
    }

    /// Reports whether the child has been reaped.
    pub(crate) fn child_reaped(&self) -> bool {
        self.child_reaped
    }

    /// Records whether the child has been reaped.
    pub(crate) fn set_child_reaped(&mut self, child_reaped: bool) {
        self.child_reaped = child_reaped;
    }

    /// Borrows the deferred cancellation intent.
    pub(super) fn release(&self) -> Option<&JobRelease> {
        self.release
            .as_ref()
    }

    /// Replaces the deferred cancellation intent.
    pub(super) fn set_release(&mut self, release: Option<JobRelease>) {
        self.release = release;
    }
}

/// Identifies the context-owned state released after a job's transport has closed.
/// Keys carry no pins; detached jobs have no associated owner cleanup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JobOwner {
    /// Addresses the pending run-shell state that consumes output and completion.
    RunShell(RunShellKey),
    /// Addresses the pending if-shell state whose branch depends on the exit status.
    IfShell(IfShellKey),
    /// Addresses the format-job cache updated by output and completion.
    FormatJob(FormatJobKey),
    /// Has no context-owned state to notify or release when the job finishes.
    #[default]
    Detached,
}

/// A finalized job's release responsibility, consumed explicitly before the next job is driven.
/// Failed launch returns the same fact for cleanup at the caller's original failure boundary.
#[derive(Debug)]
#[must_use = "dispatch the owner release at its lifecycle boundary"]
pub struct JobReleased {
    owner: JobOwner,
}

impl JobReleased {
    /// Records the owner whose release must be dispatched at this boundary.
    pub fn new(owner: JobOwner) -> Self {
        Self {
            owner,
        }
    }

    /// Returns the owner addressed by this finalized release responsibility.
    pub fn owner(&self) -> JobOwner {
        self.owner
    }
}

/// Synchronous job notification addressed to its existing context owner, separate from release.
/// Its subscription stays taken while this delivery is in flight.
#[must_use = "dispatch and finish the job notification before driving the job again"]
pub enum JobDelivery {
    /// New output is buffered; restore its subscription after notifying a surviving owner.
    Update {
        /// Registered job whose buffered output can be consumed by the recipient.
        job: JobId,
        /// Context destination captured while its update subscription is taken.
        owner: JobOwner,
    },
    /// Reaping and terminal I/O are complete; deliver once before transport quiescence.
    Complete {
        /// Job still registered for the recipient to read its output and raw wait status.
        job: JobId,
        /// Context destination captured while its one-shot completion is in flight.
        owner: JobOwner,
    },
}

/// Subscriptions addressed by the job's existing owner, without retaining executable business logic.
/// Taking a subscription suppresses reentrant delivery; completion is never restored.
#[derive(Default)]
pub struct JobNotifications {
    /// Enables output delivery when present; temporarily taken to prevent reentrant updates.
    pub update: Option<()>,
    /// Enables a single completion delivery when present; never restored after consumption.
    pub complete: Option<()>,
}

/// A ready completion must be dispatched and finished before resource quiescence can release its owner.
#[must_use = "dispatch completion or release before driving the next job"]
pub enum JobDrive {
    /// Requires synchronous owner notification and completion finishing before further driving.
    Complete(JobDelivery),
    /// The job has been finalized; the caller must dispatch its context-owner release.
    Released(JobReleased),
}

/// Upstream job scheduling states; reaping and transport termination are tracked independently.
/// `Dead` records a reaped child before terminal I/O, while `Closed` no longer counts as running.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum JobState {
    Running,
    Dead,
    Closed,
}
/// Deferred cancellation intent, suppressing callbacks while transport closure finishes.
pub(super) enum JobRelease {
    Close,
}

bitflags! {
    /// Launch and transport policy flags mirroring tmux's `JOB_*` flags.
    /// NOWAIT excludes a running job from shutdown waiting; KEEPWRITE keeps the child input open.
    #[derive(Clone, Copy, Default)]
    pub struct JobFlags: i32 {
        /// Excludes a running job from shutdown waiting, matching tmux `JOB_NOWAIT`.
        const NOWAIT = 0x1;
        /// Keeps child input open when the outbound queue drains, matching tmux `JOB_KEEPWRITE`.
        const KEEPWRITE = 0x2;
        /// Connects the child through a PTY instead of a socket pair, matching tmux `JOB_PTY`.
        const PTY = 0x4;
        /// Requests `default-shell` selection and the child SHELL update, matching tmux `JOB_DEFAULTSHELL`.
        const DEFAULTSHELL = 0x8;
        /// Keeps child stderr on the job transport instead of `/dev/null`, matching tmux `JOB_SHOWSTDERR`.
        const SHOWSTDERR = 0x10;
    }
}

impl JobNotifications {
    /// Reusable output plus one-shot completion, used by format jobs.
    pub const OUTPUT: Self = Self {
        update: Some(()),
        complete: Some(()),
    };
    /// One-shot completion, used by run-shell and if-shell.
    pub const COMPLETE: Self = Self {
        update: None,
        complete: Some(()),
    };
}

impl Drop for Job {
    /// Logs destruction only; finalization hands owner release back to the caller as data.
    fn drop(&mut self) {
        if self
            .release
            .is_none()
        {
            soma_platform::log_debug!("free job {:p}: {}", self as *const Job, LogBytes::new(&self.command));
        }
    }
}
