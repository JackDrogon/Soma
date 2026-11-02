//! This process's role: startup and daemonization, the signals it handles and ignores, its title and log.
//! Children it starts are `soma-child`'s concern.

/// Process-role bootstrap, daemon socket handoff, signal policy and exit intent.
pub mod process;
/// Signals this process sends to itself or its parent: terminate, stop and parent hang-up.
pub mod self_signals;
