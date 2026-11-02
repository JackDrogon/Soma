use std::cell::RefCell;
use std::collections::HashMap;

use soma_id::identity::JobId;
use soma_id::model_key::{FormatJobKey, IfShellKey, RunShellKey};

/// The command-domain state a running job reports to and is released into.
/// Keys carry no pins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobOwner {
    /// The pending run-shell state that consumes output and completion.
    RunShell(RunShellKey),
    /// The pending if-shell state whose branch depends on the exit status.
    IfShell(IfShellKey),
    /// The format-job cache updated by output and completion.
    FormatJob(FormatJobKey),
}

/// Which owner each running job belongs to; jobs started without one, such as copy-pipe, are absent.
#[derive(Default)]
pub struct JobOwners {
    owners: RefCell<HashMap<JobId, JobOwner>>,
}

impl JobOwners {
    /// Records the owner of a job that has just started.
    pub(crate) fn insert(&self, job: JobId, owner: JobOwner) {
        self.owners
            .borrow_mut()
            .insert(job, owner);
    }

    /// The owner a still-running job reports to.
    pub fn get(&self, job: JobId) -> Option<JobOwner> {
        self.owners
            .borrow()
            .get(&job)
            .copied()
    }

    /// Forgets a destroyed job and returns the owner to release.
    pub(crate) fn remove(&self, job: JobId) -> Option<JobOwner> {
        self.owners
            .borrow_mut()
            .remove(&job)
    }
}
