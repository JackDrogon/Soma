#![allow(unsafe_code)]

use std::io;
use std::os::fd::OwnedFd;

use bstr::BString;
use nix::sys::signal::{SaFlags, SigAction, SigHandler, SigSet, Signal};
use nix::unistd::ForkResult;
use rustix::net::{AddressFamily, SocketFlags, SocketType};
use rustix::path::Arg;

use crate::kernel::getversion;
use crate::platform::getprogname;
use crate::platform::log::LogBytes;
use crate::platform::log::{log_open, log_toggle};
use crate::text::c_string_bytes;

/// Bootstrap fork branch with sole ownership of its surviving startup socketpair endpoint.
/// Unlike upstream's PID return, the variant identifies parent versus daemon child; no child-reap
/// obligation is stored here, and each branch has already dropped its unused socket end.
pub enum DaemonFork {
    Parent(OwnedFd),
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
    let _ = name.into_with_c_str(rustix::thread::set_name);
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
pub const ROLE_SIGNALS: [i32; 8] = [
    Signal::SIGHUP as i32,
    Signal::SIGINT as i32,
    Signal::SIGUSR1 as i32,
    Signal::SIGUSR2 as i32,
    Signal::SIGTERM as i32,
    Signal::SIGCHLD as i32,
    Signal::SIGCONT as i32,
    Signal::SIGWINCH as i32,
];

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
        let _ = unsafe { nix::sys::signal::sigaction(*signal, action) };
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
        crate::log_debug!(
            "{} started ({}): version {}, socket {}, protocol {}",
            LogBytes::new(name),
            std::process::id(),
            LogBytes::new(getversion()),
            LogBytes::new(socket_path),
            protocol_version
        );
        let system = rustix::system::uname();
        crate::log_debug!(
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
        crate::log_debug!("using Rust terminfo");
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
    let (parent, child) =
        rustix::net::socketpair(AddressFamily::UNIX, SocketType::STREAM, SocketFlags::empty(), None)
            .map_err(io::Error::from)
            .unwrap_or_else(|error| crate::fatal!(error, "socketpair failed"));
    // SAFETY: the caller has unbound the core before this pre-runtime fork;
    // no other thread or lock can be inherited. Each branch drops only its
    // unused socket owner, closing it exactly once without allocation.
    match unsafe { nix::unistd::fork() } {
        Err(error) => crate::fatal!(error, "fork failed"),
        Ok(ForkResult::Child) => {
            drop(parent);
            nix::unistd::daemon(true, false).unwrap_or_else(|error| crate::fatal!(error, "daemon failed"));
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

    /// Initialized process turns use the app-owned callback before entering role maintenance.
    #[test]
    fn initialized_role_uses_the_driver_signal_callback() -> io::Result<()> {
        use crate::app::driver::{RoleDriver, run_role};
        use crate::runtime::BootstrapSignals;
        use nix::sys::signal::raise;
        use std::time::Duration;
        use tokio::time::timeout;

        const ENV: &str = "SOMA_PROCESS_SIGNAL_CHILD";
        if std::env::var_os(ENV).is_none() {
            crate::runtime::test_support::run_isolated_child(
                ENV,
                "process::process::tests::initialized_role_uses_the_driver_signal_callback",
            );
            return Ok(());
        }

        let signals = BootstrapSignals::block()?;
        run_role(|| async {
            let mut driver = RoleDriver::start(crate::app::core::test_support::test_core())?;
            assert!(
                !driver
                    .process_mut()
                    .initialized
            );
            assert!(!Process::prepare(b"uninstalled").initialized);
            let process = crate::test_support::started_process(b"signal-role-test", signals.original());
            assert!(process.initialized);
            assert_eq!(process.original_signal_mask(), signals.original());
            driver.install_process(process, |_, signum, io| {
                assert_eq!(signum, Signal::SIGUSR1 as i32);
                io.process()
                    .request_exit();
            });
            signals.restore()?;
            raise(Signal::SIGUSR1).expect("failed to deliver role signal");
            timeout(
                Duration::from_millis(250),
                driver.run_process(|_| panic!("role maintenance ran after signal requested exit")),
            )
            .await
            .expect("installed role signal callback did not request exit")?;
            assert!(
                driver
                    .process_mut()
                    .exit_requested
            );
            driver
                .shutdown()
                .await
        })?
    }

    mod process_title_thread_name {
        use super::super::set_process_title;
        use crate::platform::getprogname;
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::process::CommandExt;
        use std::process::Command;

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
                let output = Command::new(std::env::current_exe().unwrap())
                    .arg0(OsStr::from_bytes(program))
                    .args([
                        "--exact",
                        "process::process::tests::process_title_thread_name::scenario_child",
                        "--nocapture",
                    ])
                    .env("SOMA_PROCESS_TITLE", OsStr::from_bytes(title))
                    .env("SOMA_PROCESS_NAME", OsStr::from_bytes(expected))
                    .output()
                    .unwrap();
                // Then
                assert!(
                    output
                        .status
                        .success(),
                    "program={program:?}, title={title:?}: {output:?}"
                );
                assert!(String::from_utf8_lossy(&output.stdout).contains("running 1 test"), "{output:?}");
            }
        }

        /// A fresh child observes its own kernel thread name without changing another test's thread.
        #[test]
        fn scenario_child() {
            let Some(title) = std::env::var_os("SOMA_PROCESS_TITLE") else {
                return;
            };
            let expected = std::env::var_os("SOMA_PROCESS_NAME").unwrap();
            set_process_title(title.as_bytes());
            assert_eq!(
                rustix::thread::name()
                    .unwrap()
                    .as_bytes(),
                expected.as_bytes()
            );
            set_process_title(b"head\0tail");
            if getprogname().as_slice() == b"tmux" {
                assert_eq!(
                    rustix::thread::name()
                        .unwrap()
                        .as_bytes(),
                    b"tmux: head"
                );
            }
        }
    }
}
