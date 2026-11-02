use std::os::unix::process::parent_id;
use std::{io, process};

use rustix::process::{Pid, Signal, kill_process};

/// Asks this process to terminate (`SIGTERM` to itself), as `kill-server` does.
///
/// # Errors
/// `kill()` failure.
pub fn terminate_self() -> io::Result<()> {
    signal_self(Signal::TERM)
}

/// Stops this process (`SIGTSTP` to itself), as a client suspends; the caller resets the disposition first.
///
/// # Errors
/// `kill()` failure.
pub fn stop_self() -> io::Result<()> {
    signal_self(Signal::TSTP)
}

/// Hangs up this process's parent (`SIGHUP`) unless the parent is init, as `client_main()` does after a
/// detach-kill.
///
/// # Errors
/// `kill()` failure; an init or unknown parent is left alone and reports success.
pub fn hang_up_parent() -> io::Result<()> {
    let parent = parent_id();
    let Some(parent) = i32::try_from(parent)
        .ok()
        .filter(|&parent| parent > 1)
        .and_then(Pid::from_raw)
    else {
        return Ok(());
    };
    kill_process(parent, Signal::HUP).map_err(io::Error::from)
}

fn signal_self(signal: Signal) -> io::Result<()> {
    let this = Pid::from_raw(process::id().cast_signed()).expect("a process id is positive");
    kill_process(this, signal).map_err(io::Error::from)
}
