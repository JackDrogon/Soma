use bitflags::bitflags;
use bstr::BString;
use nix::unistd::Pid;
use tokio::sync::watch;

use super::job_transport::{JobControl, JobOutputSender};
use crate::kernel::identity::JobId;
use crate::kernel::model_key::{FormatJobKey, IfShellKey, RunShellKey};
use crate::platform::log::LogBytes;
use crate::runtime::StreamTerminalCause;
use crate::runtime::identity::ResourceId;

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
    source: crate::runtime::flow::ResourceEpoch,
    output: JobOutputSender,
    control: watch::Sender<JobControl>,
    input: Vec<u8>,
    terminal: Option<StreamTerminalCause>,
    child_reaped: bool,
    release: Option<JobRelease>,
}

/// Caller-supplied identity, subscriptions and transport for a newly running job.
pub struct JobInit {
    pub id: JobId,
    pub owner: JobOwner,
    pub flags: JobFlags,
    pub command: BString,
    pub pid: Option<Pid>,
    pub notifications: JobNotifications,
    pub resource: ResourceId,
    pub source: crate::runtime::flow::ResourceEpoch,
    pub output: JobOutputSender,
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
    pub(crate) fn source(&self) -> crate::runtime::flow::ResourceEpoch {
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
        std::mem::take(&mut self.input)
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
    pub(super) fn release(&self) -> &Option<JobRelease> {
        &self.release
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
    RunShell(RunShellKey),
    IfShell(IfShellKey),
    FormatJob(FormatJobKey),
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
    Update {
        job: JobId,
        owner: JobOwner,
    },
    Complete {
        job: JobId,
        owner: JobOwner,
    },
}

/// Subscriptions addressed by the job's existing owner, without retaining executable business logic.
/// Taking a subscription suppresses reentrant delivery; completion is never restored.
#[derive(Default)]
pub struct JobNotifications {
    pub update: Option<()>,
    pub complete: Option<()>,
}

/// A ready completion must be dispatched and finished before resource quiescence can release its owner.
#[must_use = "dispatch completion or release before driving the next job"]
pub enum JobDrive {
    Complete(JobDelivery),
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
        const NOWAIT = 0x1;
        const KEEPWRITE = 0x2;
        const PTY = 0x4;
        const DEFAULTSHELL = 0x8;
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
            crate::log_debug!("free job {:p}: {}", self as *const Job, LogBytes::new(&self.command));
        }
    }
}
