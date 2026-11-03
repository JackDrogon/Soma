use soma_resource::kind::Tty;
use soma_resource::port::Port;

use crate::driver::tty_restore::RestorePlan;

/// Why a started terminal stops: tmux's `tty_stop_tty()` alone keeps it for a later start, `tty_close()` ends it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TtyStop {
    /// Restore the terminal and keep its stream for a later start (detach to the shell, lock, suspend).
    Suspend,
    /// Restore the terminal, then close its stream.
    Close,
}

/// What starting a requested terminal did this turn.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TtyStart {
    /// No start was requested, or the terminal is not stopped.
    NotRequested,
    /// The terminal is nonblocking and Active; its serving tasks start in the role's TTY pass.
    Started,
    /// Its descriptor could not be made nonblocking; the terminal is now closing.
    Failed,
}

/// Tasks a terminal needs started for its current lifecycle state.
pub enum TtyTaskRequest {
    /// A started terminal: its read/write loop, the reader feeding key input and the writer acknowledging redraws.
    Serve(Port<Tty>),
    /// A stopping terminal: one task restoring it with the plan captured when it stopped.
    Restore(Port<Tty>, RestorePlan),
}

/// Where a client's terminal stream stands between identification and close.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TtyNativeLifecycle {
    /// No terminal stream has been identified yet.
    #[default]
    Unregistered,
    /// An identified terminal is waiting for its first start.
    Idle,
    /// The terminal is started: its read/write loop and sessions serve it.
    Active,
    /// Its serving tasks are gone and the terminal is being restored before the stop completes.
    Restoring {
        /// Whether the stream is kept for a later start or closed.
        intent: TtyStop,
    },
    /// Restored and kept for a later start.
    Suspended,
    /// Restored and closed.
    Closed,
}
