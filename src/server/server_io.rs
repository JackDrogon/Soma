use tokio::task::JoinSet;

use super::ServerBorrow;
use crate::client::FileEventSender;
use crate::kernel::identity::JobId;
use crate::kernel::model_key::ClientKey;
use crate::process::job_launch::{JobLaunch, admit_launch};
use crate::process::{JobNotifications, JobReleased, JobSpec, ProcessIo};
use crate::runtime::flow::{DataEntrySender, IoTaskExit};
use crate::runtime::{IoContext, IoResources, IoTaskKind, TaskMetadata};
use crate::server::tty_lifecycle::{TtyLifecycle, TtyStopStep};
use crate::tty::driver::{TtyEventSender, TtyRestore};
use crate::tty::{TtyDriveOutcome, TtyTransport};

/// Borrows process I/O and server event routes for synchronous server orchestration.
pub struct ServerIo<'a> {
    process_io: ProcessIo<'a>,
    tty_events: &'a TtyEventSender,
    file_events: &'a FileEventSender,
}

/// Owned terminal work supervised by the role, with no root retained by either task.
enum TtyTask {
    Active(TtyTransport),
    Restore(TtyRestore),
}

impl TtyTask {
    /// Runs one admitted terminal task until its write fence is ready for join observation.
    async fn run(self) -> IoTaskExit {
        match self {
            Self::Active(transport) => {
                transport
                    .run()
                    .await
            }
            Self::Restore(restore) => {
                restore
                    .run()
                    .await
            }
        }
    }
}

impl<'a> ServerIo<'a> {
    /// Assembles server routes around their process block without cloning or retaining a root.
    pub fn new(
        process_io: ProcessIo<'a>,
        tty_events: &'a TtyEventSender,
        file_events: &'a FileEventSender,
    ) -> Self {
        Self {
            process_io,
            tty_events,
            file_events,
        }
    }

    /// Borrows process facilities for a narrower operation.
    pub fn process_io(&mut self) -> &mut ProcessIo<'a> {
        &mut self.process_io
    }

    /// Borrows runtime facilities directly for an operation with no process requirements.
    pub fn io(&mut self) -> &mut IoContext<'a> {
        self.process_io
            .io()
    }

    /// Borrows the file event route independently of the mutable runtime block.
    pub fn file_events(&self) -> &'a FileEventSender {
        self.file_events
    }

    /// Splits terminal resources, routes and supervision without cloning before startup admission.
    pub(crate) fn tty_task_parts(
        &mut self,
    ) -> (&mut IoResources, &TtyEventSender, &DataEntrySender, &mut JoinSet<IoTaskExit>) {
        let (resources, data, tasks) = self
            .process_io
            .io()
            .task_parts();
        (resources, self.tty_events, data, tasks)
    }

    /// Drives terminal lifecycle synchronously; only owned transports enter the join set.
    pub(crate) fn drive_tty(&mut self, server: ServerBorrow<'_>, key: ClientKey) -> TtyDriveOutcome {
        let (resources, events, data, tasks) = self.tty_task_parts();
        let mut lifecycle = TtyLifecycle::new(server, key, resources, events, data);
        // Step 1: startup commits only after admission; failed attempts skip output and stop.
        match lifecycle.prepare_start() {
            Ok(Some((transport, commit))) => {
                let metadata = TaskMetadata::new(commit.source(), IoTaskKind::ChunkedWriter);
                let task = TtyTask::Active(transport);
                if IoContext::try_spawn_io_task(lifecycle.resources_mut(), tasks, metadata, task.run()).is_err()
                {
                    return TtyDriveOutcome::None;
                }
                lifecycle.commit_start(commit);
            }
            Ok(None) => {}
            Err(_) => return TtyDriveOutcome::None,
        }
        // Step 2: restoration commits only after its owned task enters supervision.
        match lifecycle.stop() {
            TtyStopStep::Complete(outcome) => outcome,
            TtyStopStep::Restore {
                source,
                intent,
                task,
            } => {
                let metadata = TaskMetadata::new(source, IoTaskKind::QuiesceTask);
                let task = TtyTask::Restore(*task);
                if IoContext::try_spawn_io_task(lifecycle.resources_mut(), tasks, metadata, task.run()).is_ok() {
                    lifecycle.commit_restore(intent);
                }
                TtyDriveOutcome::None
            }
        }
    }

    /// Rejects shutdown launches before server preparation reads environment, shell or home.
    pub fn run_job(
        &mut self,
        server: ServerBorrow<'_>,
        spec: JobSpec<'_>,
        notifications: JobNotifications,
    ) -> std::result::Result<JobId, JobReleased> {
        // Step 1: shutdown admission precedes all server fact sampling.
        let permit = admit_launch(
            self.process_io
                .jobs(),
            spec.owner,
        )
        .map_err(|failure| failure.released)?;
        let facts = crate::server::job_launch::snapshot(server, &spec);
        let input = JobLaunch::new(spec.command, spec.cwd, facts, spec.flags, spec.size);
        // Step 2: callers report only JobNotStarted; startup OS errors remain unreported separately.
        match self
            .process_io
            .launch_job(permit, input, notifications)
        {
            Ok(job) => Ok(job),
            Err(failure) => {
                drop(failure.error);
                Err(failure.released)
            }
        }
    }
}
