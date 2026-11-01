use rustix::process::Signal;

/// Keeps the upstream diagnostic names for the fixed set of signals delivered to both roles.
pub(super) fn name(signal: Signal) -> &'static str {
    match signal {
        Signal::HUP => "SIGHUP",
        Signal::INT => "SIGINT",
        Signal::USR1 => "SIGUSR1",
        Signal::USR2 => "SIGUSR2",
        Signal::TERM => "SIGTERM",
        Signal::CHILD => "SIGCHLD",
        Signal::CONT => "SIGCONT",
        Signal::WINCH => "SIGWINCH",
        _ => unreachable!("driver only delivers role signals"),
    }
}
