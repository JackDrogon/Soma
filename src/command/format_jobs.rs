use bstr::BString;

use crate::command::CommandBorrow;
use crate::format::FormatStartRequest;
use crate::format::jobs::format_job_cwd;
use crate::kernel::model_key::{ClientKey, FormatJobKey};
use crate::process::{JobCommand, JobFlags, JobNotifications, JobOwner, JobReleased, JobRequest, JobSpec};
use crate::server::ServerIo;

/// Launches only the ticket still held by its cache owner, at the original FIFO drain point.
/// Failed admission caches the original diagnostic before returning the separate owner release fact.
pub fn start(
    command: CommandBorrow<'_>,
    request: FormatStartRequest,
    io: &mut ServerIo<'_>,
) -> Option<JobReleased> {
    let formats = command.formats();
    let (expanded, client) = formats
        .jobs()
        .with_registry(|jobs| jobs.prepare_start(request.job, request.id))?;
    // Home remains lazy: only missing startup/session/client cwd reaches the role's cached resolver.
    let cwd = match format_job_cwd(formats, client) {
        Some(cwd) => cwd,
        None => {
            let clients = command.clients();
            clients
                .home()
                .get()
                .unwrap_or_else(|| BString::from(b"/"))
        }
    };
    let started = io.run_job(
        command.server(),
        JobSpec {
            owner: JobOwner::FormatJob(request.job),
            cwd: Some(&cwd),
            flags: JobFlags::NOWAIT,
            ..JobSpec::new(JobCommand::Shell(expanded.payload()))
        },
        JobNotifications::OUTPUT,
    );
    let job = started
        .as_ref()
        .ok()
        .copied();
    let accepted = formats
        .jobs()
        .with_registry_mut(|jobs| jobs.accept_start(request.job, request.id, job));
    if !accepted && let Some(job) = job {
        let mux = command.mux();
        mux.process()
            .enqueue_job_request(JobRequest::Close(job), mux.pending_work());
    }
    started.err()
}

/// Applies sampled lines before requesting a client redraw outside the cache borrow.
pub(crate) fn apply_update(command: CommandBorrow<'_>, key: FormatJobKey, lines: Vec<Vec<u8>>) {
    let formats = command.formats();
    let now = jiff::Timestamp::now().as_second();
    let client = formats
        .jobs()
        .with_registry_mut(|jobs| jobs.update_output(key, lines, now));
    mark_status(command, client);
}

/// Applies the sampled tail without closing or releasing the process owner.
pub(crate) fn apply_complete(command: CommandBorrow<'_>, key: FormatJobKey, output: Vec<u8>) {
    let formats = command.formats();
    let client = formats
        .jobs()
        .with_registry_mut(|jobs| jobs.complete_output(key, output));
    mark_status(command, client);
}

/// Missing clients need no redraw; the cache and client stores are never borrowed together here.
pub(crate) fn mark_status(command: CommandBorrow<'_>, client: Option<ClientKey>) {
    if let Some(client) = client {
        command
            .clients()
            .with_clients_mut(|clients| {
                if let Some(client) = clients.client_mut(client) {
                    client.request_status_redraw();
                }
            });
    }
}
