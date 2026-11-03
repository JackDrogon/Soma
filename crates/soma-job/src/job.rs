use std::rc::Rc;

use bitflags::bitflags;
use bstr::BString;
use soma_id::identity::JobId;
use soma_log::log_bytes::LogBytes;
use soma_resource::handle::Handle;
use soma_resource::kind::Fd;
use soma_resource::port::Port;
use soma_turn::scope::Scope;

use crate::job_completion::{CompletionSlot, JobCompletion};

/// Registry-owned background process, mirroring tmux's `struct job`.
///
/// The job owns its end of the child's stream: the child's output stays in the stream's input until its owner takes
/// it, and input for the child is queued on the same stream. Its I/O loop and session live in `tasks`. Normal
/// completion comes from the session's `Finished` report after child reaping and the stream's end, then releases
/// the job once.
pub(crate) struct Job {
    id: JobId,

    state: JobState,
    flags: JobFlags,
    command: BString,
    pid: Option<u32>,
    status: i32,
    notifications: JobNotifications,
    // Shared only with the command's completion future, which must not retain the registry or the job's scope.
    completion: Option<Rc<CompletionSlot>>,
    /// `None` once a cancelled job has closed its stream, as `job_free()` does.
    stream: Option<Handle<Fd>>,
    // Held only for cancellation: dropping it ends the stream's I/O loop and session.
    _tasks: Option<Scope>,
    release: Option<JobRelease>,
}

impl Job {
    /// Starts a running job around its open stream and the tasks serving it.
    pub(crate) fn new(
        id: JobId,
        flags: JobFlags,
        command: BString,
        pid: u32,
        notifications: JobNotifications,
        stream: Handle<Fd>,
        tasks: Scope,
    ) -> Self {
        Self {
            id,

            state: JobState::Running,
            flags,
            command,
            pid: Some(pid),
            status: 0,
            notifications,
            completion: None,
            stream: Some(stream),
            _tasks: Some(tasks),
            release: None,
        }
    }

    /// Returns the registry identity reserved for this job.
    pub(crate) fn id(&self) -> JobId {
        self.id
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
    pub(crate) fn pid(&self) -> Option<u32> {
        self.pid
    }

    /// Replaces the tracked child PID after reaping.
    pub(crate) fn set_pid(&mut self, pid: Option<u32>) {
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

    /// Replaces the complete notification with a sole waiter; a dropped waiter may be replaced.
    pub(crate) fn await_completion(&mut self) -> Option<JobCompletion> {
        if self
            .completion
            .as_ref()
            .is_some_and(|slot| slot.subscribed())
        {
            return None;
        }
        let slot = Rc::default();
        self.completion = Some(Rc::clone(&slot));
        self.notifications
            .complete = None;
        Some(JobCompletion::new(slot))
    }

    /// Takes the completion subscription only while its future is still alive.
    pub(crate) fn take_completion(&mut self) -> Option<Rc<CompletionSlot>> {
        self.completion
            .take()
            .filter(|slot| slot.subscribed())
    }

    /// The stream's operations while it is open.
    pub(crate) fn port(&self) -> Option<Port<Fd>> {
        self.stream
            .as_ref()?
            .port()
    }

    /// Queues bytes for the child's input (upstream `bufferevent_write(job_get_event(job), ...)`).
    pub(crate) fn write(&self, bytes: &[u8]) {
        if let Some(port) = self.port() {
            port.write(bytes);
        }
    }

    /// Takes all the child's output read so far, leaving none.
    pub(crate) fn take_output(&self) -> Vec<u8> {
        let Some(port) = self.port() else {
            return Vec::new();
        };
        let output = port.with_unread(port.start(), <[u8]>::to_vec);
        port.consume(port.end());
        output
    }

    /// Takes the complete LF-terminated lines of output, each without its LF and a CR right before it; an incomplete
    /// last line stays for the next call.
    pub(crate) fn take_lines(&self) -> Vec<Vec<u8>> {
        let Some(port) = self.port() else {
            return Vec::new();
        };
        let start = port.start();
        let (lines, consumed) = port.with_unread(start, |output| {
            let Some(last) = output
                .iter()
                .rposition(|byte| *byte == b'\n')
            else {
                return (Vec::new(), 0);
            };
            let lines = output[..last]
                .split(|byte| *byte == b'\n')
                .map(|line| {
                    line.strip_suffix(b"\r")
                        .unwrap_or(line)
                        .to_vec()
                })
                .collect();
            (lines, last + 1)
        });
        port.consume(start.advanced(consumed));
        lines
    }

    /// Closes the stream at once and cancels its tasks, as `job_free()` frees the bufferevent and closes the fd.
    pub(crate) fn close_stream(&mut self) {
        self._tasks = None;
        // Dropping the owning handle releases the descriptor in this call.
        self.stream = None;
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

/// Synchronous job notification for whoever started the job, separate from release.
/// Its subscription stays taken while this delivery is in flight.
#[must_use = "dispatch and finish the job notification before driving the job again"]
pub enum JobDelivery {
    /// New output is buffered; restore its subscription after notifying the job's starter.
    Update {
        /// Registered job whose buffered output can be consumed by the recipient.
        job: JobId,
    },
    /// Reaping and terminal I/O are complete; deliver once before transport quiescence.
    Complete {
        /// Job still registered for the recipient to read its output and raw wait status.
        job: JobId,
    },
}

/// Subscriptions chosen by whoever started the job, without retaining executable business logic.
/// Taking a subscription suppresses reentrant delivery; completion is never restored.
#[derive(Default)]
pub struct JobNotifications {
    /// Enables output delivery when present; temporarily taken to prevent reentrant updates.
    pub update: Option<()>,
    /// Enables a single completion delivery when present; never restored after consumption.
    pub complete: Option<()>,
}

/// What the role's job pass does with one report: dispatch a notification or release the job's owner.
#[must_use = "dispatch the notification or release before applying the next report"]
pub enum JobStep {
    /// Requires synchronous notification and its corresponding finish operation.
    Deliver(JobDelivery),
    /// The job has been destroyed; whoever started it releases the state it keyed by this ID.
    Released(JobId),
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
            soma_log::log_debug!("free job {:p}: {}", self as *const Job, LogBytes::new(&self.command));
        }
    }
}
