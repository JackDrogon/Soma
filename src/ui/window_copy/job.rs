use super::*;
use crate::process::job::{JobCommand, JobFlags, JobSpec};

pub(super) struct CopyJobStart {
    command: BString,
    bytes: Vec<u8>,
    session: Option<CopyJobSession>,
}

impl CopyJobStart {
    pub(super) fn schedule(
        mode: &mut ModeCtx<'_>,
        session: Option<SessionKey>,
        command: Option<&BStr>,
        buffer: Option<&[u8]>,
    ) {
        let command = match command {
            Some(command) if !command.is_empty() => BString::from(command),
            _ => option_string(mode.core(), OptionOwner::Global, b"copy-command"),
        };
        if command.is_empty() {
            return;
        }
        // Upstream starts the job even without a selection, writing an empty payload.
        let bytes = buffer
            .unwrap_or_default()
            .to_vec();
        let session = match session {
            None => None,
            Some(key) => {
                mode.core()
                    .sessions()
                    .pin(key, b"copy job");
                Some(CopyJobSession {
                    cleanup: mode
                        .core()
                        .cleanup_token(),
                    key,
                })
            }
        };
        let start = Self {
            command,
            bytes,
            session,
        };
        let item = QueueItemBatch::callback(b"window_copy_job_start", move |item, io| {
            window_copy_job_start(item, start, io)
        });
        mode.core()
            .command_queues()
            .append(None, item);
    }
}

struct CopyJobSession {
    cleanup: std::sync::Weak<CoreState>,
    key: SessionKey,
}

impl Drop for CopyJobSession {
    fn drop(&mut self) {
        if let Some(core) = self
            .cleanup
            .upgrade()
        {
            core.sessions()
                .unpin(self.key, b"copy job");
        }
    }
}

fn window_copy_job_start(
    _item: QueueItemId,
    start: CopyJobStart,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let job = job_run(
        io,
        JobSpec {
            session: start
                .session
                .as_ref()
                .map(|session| session.key),
            flags: JobFlags::NOWAIT,
            ..JobSpec::new(JobCommand::Shell(&start.command))
        },
        JobCallbacks::default(),
    );
    if let Some(job) = job {
        let _ = io
            .jobs_mut()
            .write(job, &start.bytes);
    }
    Ok(CmdFlow::Normal)
}
