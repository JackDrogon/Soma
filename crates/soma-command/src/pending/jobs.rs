use soma_format::jobs::format_job::format_job_closed_for_key;
use soma_id::identity::JobId;
use soma_job::job::JobNotifications;
use soma_server::job_launch::JobSpec;
use soma_server::server_io::ServerIo;

use crate::command_borrow::CommandBorrow;
use crate::pending::if_shell::IfShellState;
use crate::pending::job_owner::JobOwner;
use crate::pending::run_shell::RunShellState;

/// Starts a job that reports to `owner`.
///
/// # Errors
/// A job that did not start hands `owner` back; the caller reports the failure, then [`release`]s it.
pub fn start(
    command: CommandBorrow<'_>,
    io: &mut ServerIo<'_>,
    spec: JobSpec<'_>,
    owner: JobOwner,
    notifications: JobNotifications,
) -> Result<JobId, JobOwner> {
    let Some(job) = io.run_job(command.server(), spec, notifications) else {
        return Err(owner);
    };
    command
        .command_state()
        .job_owners()
        .insert(job, owner);
    Ok(job)
}

/// Returns an owner's retained state, before the next job is driven.
/// Failed launches call this after their original error/queue-continuation steps.
pub fn release(command: CommandBorrow<'_>, owner: JobOwner) {
    match owner {
        JobOwner::RunShell(key) => RunShellState::remove(command, key),
        JobOwner::IfShell(key) => IfShellState::release(command, key),
        JobOwner::FormatJob(key) => format_job_closed_for_key(command.formats(), key),
    }
}

/// Releases the owner of a job the registry has destroyed; ownerless jobs release nothing.
pub fn release_job(command: CommandBorrow<'_>, job: JobId) {
    let owner = command
        .command_state()
        .job_owners()
        .remove(job);
    if let Some(owner) = owner {
        release(command, owner);
    }
}
