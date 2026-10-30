use crate::command::CommandBorrow;
use crate::kernel::model_key::{CopyJobId, CopyJobKey, SessionKey};
use crate::kernel::slots::SlotMap;
use crate::mux::session::Sessions;
use crate::process::{JobCommand, JobFlags, JobNotifications, JobSpec};
use crate::queue::Continuation;
use crate::queue::QueueItemBatch;
use crate::server::ServerIo;
use bstr::BString;
use std::cell::RefCell;

/// Payload and session pin retained only until start or explicit cancellation, never job completion.
struct CopyJobStart {
    command: BString,
    bytes: Vec<u8>,
    session: Option<SessionKey>,
}

/// Interaction-owned deferred copy jobs; shutdown drops records without calling other repositories.
#[derive(Default)]
pub struct CopyJobs {
    starts: RefCell<SlotMap<CopyJobId, CopyJobStart>>,
}

impl CopyJobs {
    /// Retains the session at admission, before the once-only start is enqueued.
    pub(crate) fn prepare(
        &self,
        command: CommandBorrow<'_>,
        session: Option<SessionKey>,
        shell_command: BString,
        bytes: Vec<u8>,
    ) -> QueueItemBatch {
        if let Some(session) = session {
            Sessions::new(command.mux()).pin(session, b"copy job");
        }
        let start = CopyJobStart {
            command: shell_command,
            bytes,
            session,
        };
        let id = self
            .starts
            .borrow_mut()
            .insert(start);
        QueueItemBatch::continuation(
            b"window_copy_job_start",
            Continuation::StartCopyJob {
                token: CopyJobKey::new(id),
            },
        )
    }

    /// Starts NOWAIT work and releases the session immediately, including the failed-start path.
    pub(crate) fn start(&self, command: CommandBorrow<'_>, token: CopyJobKey, io: &mut ServerIo<'_>) {
        let start = self.take(token);
        let job = io.run_job(
            command.server(),
            JobSpec {
                session: start.session,
                flags: JobFlags::NOWAIT,
                ..JobSpec::new(JobCommand::Shell(&start.command))
            },
            JobNotifications::default(),
        );
        match job {
            Ok(job) => {
                // Copy-pipe has always ignored startup and payload-write errors.
                let _ = io
                    .process_io()
                    .jobs_mut()
                    .write(job, &start.bytes);
            }
            Err(released) => crate::command::jobs::release(command, released),
        }
        start.release(command);
    }

    /// Cancels unused queue work at the original capture-disposal boundary.
    pub(crate) fn cancel(&self, token: CopyJobKey, command: CommandBorrow<'_>) {
        self.take(token)
            .release(command);
    }

    /// Retires the start identity and ends the repository borrow before IO or pin release.
    fn take(&self, token: CopyJobKey) -> CopyJobStart {
        self.starts
            .borrow_mut()
            .remove(token.into_inner())
            .expect("copy job is registered")
    }
}

impl CopyJobStart {
    /// Returns the enqueue-time session pin before dropping the payload owner.
    fn release(self, command: CommandBorrow<'_>) {
        let Self {
            command: shell_command,
            bytes,
            session,
        } = self;
        drop(shell_command);
        drop(bytes);
        if let Some(session) = session {
            Sessions::new(command.mux()).unpin(session, b"copy job");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::queue::queues::CommandQueues;
    use crate::mux::test_support::model_registry;

    #[test]
    fn cancelling_an_unqueued_start_releases_the_record_and_session_pin() {
        let core = crate::command::test_support::test_core();
        let command = core.command_borrow();
        let session = crate::mux::test_support::register_session(core.mux_borrow(), 0, b"copy-cancel", 1);
        let batch = command
            .copy_jobs()
            .prepare(core.command_borrow(), Some(session), BString::from(b"cat"), vec![0, 255]);
        let jobs = command.copy_jobs();
        assert_eq!(
            jobs.starts
                .borrow()
                .keys()
                .count(),
            1
        );
        assert_eq!(
            core.mux_borrow()
                .with_registry(|registry| model_registry::session_pins(registry, session)),
            Some(2)
        );
        CommandQueues::new(command).discard_batch(batch);
        assert_eq!(
            jobs.starts
                .borrow()
                .keys()
                .count(),
            0
        );
        assert_eq!(
            core.mux_borrow()
                .with_registry(|registry| model_registry::session_pins(registry, session)),
            Some(1)
        );
    }
}
