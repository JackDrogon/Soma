//! Spawn kinds reported by the `spawn_start`/`spawn_parent` USDT probes; the values are the external collector's
//! contract and must not change.

/// A program on its own terminal (a pane).
pub const PANE: u8 = 1;
/// A shell command on a socket pair or terminal (a job).
pub const JOB: u8 = 2;
/// A shell command fed by and feeding a pipe (pipe-pane).
pub const PIPE_PANE: u8 = 3;
