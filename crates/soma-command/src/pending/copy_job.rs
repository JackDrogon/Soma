use std::cell::RefCell;

use bstr::BString;
use soma_kernel::model_key::{CopyJobId, CopyJobKey, SessionKey};
use soma_mux::session::sessions::Sessions;
use soma_process::job::{JobFlags, JobNotifications};
use soma_process::job_launch::{JobCommand, JobSpec};
use soma_queue::continuation::Continuation;
use soma_queue::queue_item_batch::QueueItemBatch;
use soma_server::server_io::ServerIo;
use soma_slots::slot_map::SlotMap;

use crate::command_borrow::CommandBorrow;
use crate::pending::jobs;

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
    pub fn prepare(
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
            Err(released) => jobs::release(command, released),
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

    #[test]
    fn cancelling_an_unqueued_start_releases_the_record_and_session_pin() {
        use soma_config::options::option_store::OptionStore;
        use soma_config::options::schema::OptionScope;
        use soma_kernel::deferred_free::DeferredFree;
        use soma_mux::session::sessions::SessionInit;

        use crate::queue::queues::CommandQueues;
        use crate::test_fixtures;
        let core = test_fixtures::test_core();
        let command = core.command_borrow();
        let sessions = Sessions::new(core.mux_borrow());
        let session = sessions.register_session(SessionInit {
            prefix: None,
            name: Some(b"copy-cancel"),
            cwd: None,
            environment: Box::default(),
            options: Box::new(OptionStore::new(Some(OptionScope::SESSION))),
            termios: None,
        });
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
        sessions.unpin(session, b"test owner");
        let mut cutoff = core.deferred_free_turn_cutoff(64);
        assert_eq!(core.pop_deferred_free(&mut cutoff), None);
        assert!(
            sessions
                .take_reclaimable_session(session)
                .is_none()
        );
        CommandQueues::new(command).discard_batch(batch);
        assert_eq!(
            jobs.starts
                .borrow()
                .keys()
                .count(),
            0
        );
        let mut cutoff = core.deferred_free_turn_cutoff(64);
        assert_eq!(core.pop_deferred_free(&mut cutoff), Some(DeferredFree::Session(session)));
        assert!(
            sessions
                .take_reclaimable_session(session)
                .is_some()
        );
    }
}
