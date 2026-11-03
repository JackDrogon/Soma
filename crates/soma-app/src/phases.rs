use soma_turn::scheduler::Phase;

/// Home phase of pane stream I/O loops and sessions.
pub(crate) const ENDPOINT: Phase = Phase::new(0);

/// Home phase of IPC peer socket I/O loops and sessions, drained where the role services its peers.
pub(crate) const PEER: Phase = Phase::new(1);

/// Home phase of the client process's local file stream I/O loops and sessions, drained in the role's file pass.
pub(crate) const FILE: Phase = Phase::new(2);

/// Home phase of job stream I/O loops and sessions, drained in the role's job pass.
pub(crate) const JOB: Phase = Phase::new(3);

/// Home phase of client terminal I/O loops, readers, writers and restore tasks, drained in the role's TTY pass.
pub(crate) const TTY: Phase = Phase::new(4);

/// Home phase of waiting command tasks, drained after files and before the first command queue pass.
pub(crate) const COMMAND: Phase = Phase::new(5);

/// Other phases are introduced with their resource migrations.
pub(crate) const PHASE_COUNT: usize = 6;
