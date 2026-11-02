#![allow(unsafe_code, reason = "audited OS boundary; every unsafe block carries `// SAFETY:`")]

use nix::sys::signal;
use nix::sys::signal::{SigAction, Signal};

/// Applies prepared default/ignore dispositions in slice order, intentionally ignoring syscall failures.
/// Callers must supply `SigDfl` or `SigIgn`, not a Rust handler. Also used in allocation-free post-fork
/// trampolines; this does not change the signal mask or register driver receivers.
pub fn set_signal_dispositions(signals: &[Signal], action: &SigAction) {
    for signal in signals {
        // SAFETY: callers install only SigDfl or SigIgn, never a Rust handler.
        // The initialized action stays live; sigaction is async-signal-safe,
        // does not allocate or lock, and is also used by the post-fork child.
        let _ = unsafe { signal::sigaction(*signal, action) };
    }
}
