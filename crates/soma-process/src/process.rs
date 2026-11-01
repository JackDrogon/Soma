#![allow(unsafe_code, reason = "audited OS boundary; every unsafe block carries `// SAFETY:`")]

use std::os::fd::OwnedFd;
use std::{io, process};

use bstr::BString;
use nix::sys::signal;
use nix::sys::signal::{SaFlags, SigAction, SigHandler, SigSet, Signal};
use nix::unistd;
use nix::unistd::ForkResult;
use rustix::net::{AddressFamily, SocketFlags, SocketType};
use rustix::path::Arg;
use rustix::{net, system, thread};
use soma_kernel::version::getversion;
use soma_platform::log::log_bytes::LogBytes;
use soma_platform::log::logger::{log_open, log_toggle};
use soma_platform::process_name::getprogname;
use soma_text::c_string::c_string_bytes;

/// Bootstrap fork branch with sole ownership of its surviving startup socketpair endpoint.
/// Unlike upstream's PID return, the variant identifies parent versus daemon child; no child-reap
/// obligation is stored here, and each branch has already dropped its unused socket end.
pub enum DaemonFork {
    /// Original process retaining the endpoint used to communicate with the daemon child.
    Parent(OwnedFd),
    /// Daemonized server retaining the endpoint used to communicate with the original process.
    Child(OwnedFd),
}

/// Keep the upstream two 16-byte buffers and last-space truncation rule.
fn set_process_title(title: &[u8]) {
    let program = getprogname();
    let program = c_string_bytes(&program);
    let title = c_string_bytes(title);
    let title = &title[..title
        .len()
        .min(15)];
    let mut name = [0; 16];
    for (index, byte) in program
        .iter()
        .chain(b": ")
        .chain(title)
        .take(15)
        .enumerate()
    {
        name[index] = *byte;
    }
    if program.len() + 2 + title.len() >= name.len()
        && let Some(space) = name
            .iter()
            .rposition(|&byte| byte == b' ')
    {
        name[space] = 0;
    }
    let name = c_string_bytes(&name);
    let _ = name.into_with_c_str(thread::set_name);
}

/// Driver-owned process identity and signal state, mirroring upstream `struct tmuxproc`.
/// Retains the bootstrap signal mask for child exec preparation, but owns
/// no child PID and performs no reaping: the server's SIGCHLD path handles pane and job statuses.
pub struct Process {
    name: BString,
    exit_requested: bool,
    initialized: bool,
    original_signal_mask: SigSet,
}

impl Default for Process {
    /// Creates an uninstalled role process without installing signal policy.
    /// The explicit initialization flag distinguishes this placeholder from an initialized role.
    fn default() -> Self {
        Self {
            name: BString::default(),
            exit_requested: false,
            initialized: false,
            original_signal_mask: SigSet::empty(),
        }
    }
}

/// Signals dispatched by each role in the fixed order from `proc_set_signals()`.
pub const ROLE_SIGNALS: [i32; 8] = {
    use rustix::process::Signal;

    [
        Signal::HUP.as_raw(),
        Signal::INT.as_raw(),
        Signal::USR1.as_raw(),
        Signal::USR2.as_raw(),
        Signal::TERM.as_raw(),
        Signal::CHILD.as_raw(),
        Signal::CONT.as_raw(),
        Signal::WINCH.as_raw(),
    ]
};

/// Dispositions always reset by `proc_clear_signals()`, including server bootstrap with `defaults = false`.
pub(crate) const PROC_SIGNAL_DEFAULTS_BEFORE_BACKEND: &[Signal] = &[Signal::SIGPIPE, Signal::SIGTSTP];
/// Additional role dispositions reset for child exec when `defaults = true`; not signal dispatch order.
pub(crate) const PROC_SIGNAL_DEFAULTS_AFTER_BACKEND: &[Signal] = &[
    Signal::SIGINT,
    Signal::SIGQUIT,
    Signal::SIGHUP,
    Signal::SIGCHLD,
    Signal::SIGCONT,
    Signal::SIGTERM,
    Signal::SIGUSR1,
    Signal::SIGUSR2,
    Signal::SIGWINCH,
];
const PROC_SIGNAL_IGNORED: &[Signal] =
    &[Signal::SIGPIPE, Signal::SIGTSTP, Signal::SIGTTIN, Signal::SIGTTOU, Signal::SIGQUIT];

/// Applies prepared default/ignore dispositions in slice order, intentionally ignoring syscall failures.
/// Callers must supply `SigDfl` or `SigIgn`, not a Rust handler. Also used in the allocation-free
/// post-fork trampoline; this does not change the signal mask or register driver receivers.
pub fn reset_signal_dispositions(signals: &[Signal], action: &SigAction) {
    for signal in signals {
        // SAFETY: callers install only SigDfl or SigIgn, never a Rust handler.
        // The initialized action stays live; sigaction is async-signal-safe,
        // does not allocate or lock, and is also used by the post-fork child.
        let _ = unsafe { signal::sigaction(*signal, action) };
    }
}

/// Restores upstream `proc_clear_signals()`'s default-disposition groups without altering the signal mask.
/// Always resets PIPE/TSTP and additionally resets the role group when `defaults` is true.
/// Does not drop the driver's signal receiver objects; syscall failures are ignored.
pub fn proc_clear_signals(defaults: bool) {
    let action = SigAction::new(SigHandler::SigDfl, SaFlags::SA_RESTART, SigSet::empty());
    reset_signal_dispositions(PROC_SIGNAL_DEFAULTS_BEFORE_BACKEND, &action);
    if defaults {
        reset_signal_dispositions(PROC_SIGNAL_DEFAULTS_AFTER_BACKEND, &action);
    }
}

impl Process {
    /// Initializes the role's process identity, logger, process title and signal dispositions.
    /// Port of `proc_start()` plus signal setup; called with bootstrap signals blocked, before
    /// restoring the mask. Retains `original_mask` for later child exec preparation.
    pub fn start(socket_path: &[u8], name: &[u8], original_mask: SigSet, protocol_version: u32) -> Self {
        log_open(name);
        let mut title = Vec::with_capacity(name.len() + socket_path.len() + 3);
        title.extend_from_slice(name);
        title.extend_from_slice(b" (");
        title.extend_from_slice(socket_path);
        title.push(b')');
        set_process_title(&title);
        soma_platform::log_debug!(
            "{} started ({}): version {}, socket {}, protocol {}",
            LogBytes::new(name),
            process::id(),
            LogBytes::new(getversion()),
            LogBytes::new(socket_path),
            protocol_version
        );
        let system = system::uname();
        soma_platform::log_debug!(
            "on {} {} {}",
            LogBytes::new(
                system
                    .sysname()
                    .to_bytes()
            ),
            LogBytes::new(
                system
                    .release()
                    .to_bytes()
            ),
            LogBytes::new(
                system
                    .version()
                    .to_bytes()
            )
        );
        soma_platform::log_debug!("using Rust terminfo");
        let mut process = Self::prepare(name);
        process.original_signal_mask = original_mask;
        process.set_signals();
        process
    }

    /// Builds role state with an owned name, without installing signals or opening the logger.
    fn prepare(name: &[u8]) -> Self {
        Self {
            name: BString::from(name),
            ..Self::default()
        }
    }

    /// Marks the process initialized and ignores the upstream process-level signal group.
    /// Port of `proc_set_signals()`'s disposition setup; driver receivers are installed separately.
    fn set_signals(&mut self) {
        self.initialized = true;
        let action = SigAction::new(SigHandler::SigIgn, SaFlags::SA_RESTART, SigSet::empty());
        reset_signal_dispositions(PROC_SIGNAL_IGNORED, &action);
    }

    /// Bootstrap signal mask copied for child exec preparation, before role signal policy was installed.
    pub fn original_signal_mask(&self) -> SigSet {
        self.original_signal_mask
    }

    /// Latches a loop-exit request; peer flushing and resource retirement remain explicit loop stages.
    pub fn request_exit(&mut self) {
        self.exit_requested = true;
    }

    /// Whether the role has latched a process-loop exit request.
    pub fn exit_requested(&self) -> bool {
        self.exit_requested
    }

    /// Whether process-level signal policy has been installed.
    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    /// The owned process-role name used by loop diagnostics.
    pub fn name(&self) -> &[u8] {
        &self.name
    }

    /// Toggles the process-role log using this role's recorded name; does not change peer state.
    pub fn toggle_log(&self) {
        log_toggle(&self.name);
    }
}

/// Creates the startup socketpair, forks and daemonizes the child before any role runtime exists.
/// Port of `proc_fork_and_daemon()`: parent and child each close the unused endpoint and return the
/// other as an owned descriptor. Socketpair, fork or daemon failure is fatal; daemonization keeps
/// the working directory but redirects standard descriptors. This is bootstrap, not an exec trampoline.
///
/// # Safety
/// Called before the role runtime starts, with no other threads or held locks.
/// The daemon child resumes Rust only under that single-threaded bootstrap contract.
pub unsafe fn proc_fork_and_daemon() -> DaemonFork {
    let (parent, child) = net::socketpair(AddressFamily::UNIX, SocketType::STREAM, SocketFlags::empty(), None)
        .map_err(io::Error::from)
        .unwrap_or_else(|error| soma_platform::fatal!(error, "socketpair failed"));
    // SAFETY: the caller has unbound the core before this pre-runtime fork;
    // no other thread or lock can be inherited. Each branch drops only its
    // unused socket owner, closing it exactly once without allocation.
    match unsafe { unistd::fork() } {
        Err(error) => soma_platform::fatal!(error, "fork failed"),
        Ok(ForkResult::Child) => {
            drop(parent);
            unistd::daemon(true, false).unwrap_or_else(|error| soma_platform::fatal!(error, "daemon failed"));
            DaemonFork::Child(child)
        }
        Ok(ForkResult::Parent {
            ..
        }) => {
            drop(child);
            DaemonFork::Parent(parent)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Given the fixed Linux role set, when installed, then its dispatch order stays unchanged.
    #[test]
    fn role_signal_numbers_keep_dispatch_order() {
        // When / Then
        assert_eq!(ROLE_SIGNALS, [1, 2, 10, 12, 15, 17, 18, 28]);
    }

    /// A prepared role is not initialized until it starts.
    #[test]
    fn prepared_role_is_not_initialized() {
        assert!(!Process::prepare(b"uninstalled").initialized);
    }

    mod process_title_thread_name {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        use soma_platform::process_name::getprogname;
        use soma_test_harness::child_test::ChildTest;

        use super::super::set_process_title;

        /// Given raw titles and short or long program names, when applied, then the buffers and last-space cut stay exact.
        #[test]
        fn truncation_and_raw_bytes_match_the_process_name() {
            // Given
            let cases: [(&[u8], &[u8], &[u8]); 6] = [
                (b"tmux", b"pane", b"tmux: pane"),
                (b"tmux", b"", b"tmux: "),
                (b"tmux", b"abcdefghijklmno", b"tmux:"),
                (b"tmux", b"first second third", b"tmux: first"),
                (b"tmux", b"title-\xfe", b"tmux: title-\xfe"),
                (b"longprogramname", b"pane", b"longprogramname"),
            ];
            for (program, title, expected) in cases {
                // When
                let child = ChildTest::new("process::tests::process_title_thread_name::scenario_child")
                    .arg0(OsStr::from_bytes(program))
                    .env("SOMA_PROCESS_TITLE", OsStr::from_bytes(title))
                    .env("SOMA_PROCESS_NAME", OsStr::from_bytes(expected));
                let output = child.output();
                // Then
                assert!(
                    output
                        .status
                        .success(),
                    "program={program:?}, title={title:?}: {output:?}"
                );
            }
        }

        /// A fresh child observes its own kernel thread name without changing another test's thread.
        #[test]
        fn scenario_child() {
            use std::env;

            use rustix::thread;
            let Some(title) = env::var_os("SOMA_PROCESS_TITLE") else {
                return;
            };
            let expected = env::var_os("SOMA_PROCESS_NAME").unwrap();
            set_process_title(title.as_bytes());
            assert_eq!(
                thread::name()
                    .unwrap()
                    .as_bytes(),
                expected.as_bytes()
            );
            set_process_title(b"head\0tail");
            if getprogname().as_slice() == b"tmux" {
                assert_eq!(
                    thread::name()
                        .unwrap()
                        .as_bytes(),
                    b"tmux: head"
                );
            }
        }
    }
}
