use soma_format::jobs::format_job::format_job_closed_for_key;
use soma_process::job::{JobOwner, JobReleased};

use crate::command_borrow::CommandBorrow;
use crate::pending::if_shell::IfShellState;
use crate::pending::run_shell::RunShellState;

/// Returns an owner's retained state after finalization, before the next job is driven.
/// Failed launches call this after their original error/queue-continuation steps.
pub fn release(command: CommandBorrow<'_>, released: JobReleased) {
    match released.owner() {
        JobOwner::RunShell(key) => RunShellState::remove(
            command
                .mux()
                .deadlines(),
            command,
            key,
        ),
        JobOwner::IfShell(key) => IfShellState::release(command, key),
        JobOwner::FormatJob(key) => format_job_closed_for_key(command.formats(), key),
        JobOwner::Detached => {}
    }
}
