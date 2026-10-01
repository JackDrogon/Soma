//! Role signal delivery: counting handlers that share one wake socket.
//!
//! Every handler records its own delivery and then writes one byte to a
//! nonblocking socket pair whose read end the role driver polls. One readiness
//! check per driver wake replaces polling a Tokio listener per signal.
#![allow(unsafe_code)]

use std::collections::VecDeque;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream as StdUnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::task::{Context, Poll};

use signal_hook_registry::{SigId, register, unregister};
use tokio::net::UnixStream;

use crate::platform::libc_bindings::{SIGCHLD, SIGCONT, SIGHUP, SIGINT, SIGTERM, SIGUSR1, SIGUSR2, SIGWINCH};

static CLAIMED_SIGNALS: AtomicU64 = AtomicU64::new(0);
pub(crate) const ROLE_SIGNALS: [i32; 8] =
    [SIGHUP, SIGINT, SIGUSR1, SIGUSR2, SIGTERM, SIGCHLD, SIGCONT, SIGWINCH];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct DeliveryCount {
    pub count: usize,
    pub overflowed: bool,
}

struct DeliveryState {
    count: AtomicUsize,
    overflowed: AtomicBool,
    #[cfg(test)]
    probe: Option<HandlerProbe>,
}

pub(super) struct SignalReceiver {
    state: Arc<DeliveryState>,
    registration: Option<SigId>,
}

/// What every role signal handler shares: it records its own delivery, then
/// raises `pending` and writes one byte to `writer`.
struct WakeShared {
    pending: AtomicBool,
    writer: OwnedFd,
}

/// The role's view of all signal handlers. `pending` makes a recorded delivery
/// visible to the very next poll; the socket only wakes a sleeping role, since
/// the reactor sees its bytes one turn later. The handlers keep the write end,
/// so it closes once the last one is unregistered.
pub(super) struct SignalWake {
    reader: UnixStream,
    shared: Arc<WakeShared>,
}

struct RoleSignalSource {
    signum: i32,
    receiver: SignalReceiver,
}

/// The process role's unique installed signal receivers and undispatched facts.
pub(crate) struct RoleSignalReceivers {
    wake: SignalWake,
    sources: Vec<RoleSignalSource>,
    outstanding: [usize; ROLE_SIGNALS.len()],
    queued: [bool; ROLE_SIGNALS.len()],
    ready: VecDeque<usize>,
}

impl RoleSignalReceivers {
    /// Installs each role receiver exactly once inside the active role runtime.
    pub(crate) fn install() -> io::Result<Self> {
        let wake = SignalWake::new()?;
        let mut sources = Vec::new();
        sources
            .try_reserve_exact(ROLE_SIGNALS.len())
            .map_err(|_| out_of_memory())?;
        let mut ready = VecDeque::new();
        ready
            .try_reserve_exact(ROLE_SIGNALS.len())
            .map_err(|_| out_of_memory())?;
        for signum in ROLE_SIGNALS {
            sources.push(RoleSignalSource {
                signum,
                receiver: SignalReceiver::new(signum, &wake)?,
            });
        }

        Ok(Self {
            wake,
            sources,
            outstanding: [0; ROLE_SIGNALS.len()],
            queued: [false; ROLE_SIGNALS.len()],
            ready,
        })
    }

    /// Collects completed handler deliveries without collapsing counted facts.
    pub(crate) fn poll_progress(&mut self, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self
            .wake
            .poll_ready(context)
        {
            Poll::Ready(Ok(())) => {}
            Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
            Poll::Pending
                if self
                    .ready
                    .is_empty() =>
            {
                return Poll::Pending;
            }
            Poll::Pending => return Poll::Ready(Ok(())),
        }
        // The wake bytes are consumed before the counts are taken, so a
        // delivery that lands in between leaves a byte for the next poll.
        for index in 0..self
            .sources
            .len()
        {
            let source = &mut self.sources[index];
            let delivered = source
                .receiver
                .take_deliveries();
            if delivered.overflowed {
                return Poll::Ready(Err(delivery_count_overflow()));
            }
            // SIGCHLD only says that some child changed state; reaping finds
            // out how many, so its deliveries are not counted.
            let calls = if source.signum == SIGCHLD {
                usize::from(delivered.count != 0)
            } else {
                delivered.count
            };
            if calls == 0 {
                continue;
            }

            self.outstanding[index] = match self.outstanding[index].checked_add(calls) {
                Some(total) => total,
                None => return Poll::Ready(Err(delivery_count_overflow())),
            };
            if !self.queued[index] {
                self.queued[index] = true;
                self.ready
                    .push_back(index);
            }
        }

        if self
            .ready
            .is_empty()
        {
            Poll::Pending
        } else {
            Poll::Ready(Ok(()))
        }
    }

    /// Dispatches at most `limit` facts, retaining the remainder in role order.
    pub(crate) fn dispatch_bounded(&mut self, limit: usize, mut dispatch: impl FnMut(i32)) -> usize {
        let mut dispatched = 0;
        while dispatched < limit {
            let Some(index) = self
                .ready
                .pop_front()
            else {
                break;
            };
            self.queued[index] = false;
            let calls = self.outstanding[index].min(limit - dispatched);
            self.outstanding[index] -= calls;
            let signum = self.sources[index].signum;
            for _ in 0..calls {
                dispatch(signum);
            }
            dispatched += calls;

            if self.outstanding[index] != 0 {
                self.queued[index] = true;
                self.ready
                    .push_back(index);
            }
        }
        dispatched
    }

    #[cfg(test)]
    pub(crate) fn has_pending(&self) -> bool {
        !self
            .ready
            .is_empty()
    }

    #[cfg(test)]
    pub(crate) fn delivery_count_for_test(&self, signum: i32) -> usize {
        let index = self
            .sources
            .iter()
            .position(|source| source.signum == signum)
            .expect("signal is outside the role set");
        self.outstanding[index].saturating_add(
            self.sources[index]
                .receiver
                .count_for_test(),
        )
    }
}

impl DeliveryState {
    fn new() -> Self {
        Self {
            count: AtomicUsize::new(0),
            overflowed: AtomicBool::new(false),
            #[cfg(test)]
            probe: None,
        }
    }

    fn record(&self) {
        let mut current = self
            .count
            .load(Ordering::Relaxed);
        loop {
            if current == usize::MAX {
                self.overflowed
                    .store(true, Ordering::Release);
                break;
            }
            match self
                .count
                .compare_exchange_weak(current, current + 1, Ordering::Relaxed, Ordering::Relaxed)
            {
                Ok(_) => break,
                Err(observed) => current = observed,
            }
        }

        #[cfg(test)]
        if let Some(probe) = &self.probe {
            probe
                .entered
                .store(true, Ordering::Release);
            while !probe
                .release
                .load(Ordering::Acquire)
            {
                std::hint::spin_loop();
            }
        }
    }

    fn take(&self) -> DeliveryCount {
        DeliveryCount {
            count: self
                .count
                .swap(0, Ordering::AcqRel),
            overflowed: self
                .overflowed
                .swap(false, Ordering::AcqRel),
        }
    }
}

impl SignalWake {
    pub(super) fn new() -> io::Result<Self> {
        let (reader, writer) = StdUnixStream::pair()?;
        reader.set_nonblocking(true)?;
        // A handler must never block: a full socket already holds a wake.
        writer.set_nonblocking(true)?;
        Ok(Self {
            reader: UnixStream::from_std(reader)?,
            shared: Arc::new(WakeShared {
                pending: AtomicBool::new(false),
                writer: OwnedFd::from(writer),
            }),
        })
    }

    /// Ready when a handler recorded a delivery since the last ready poll.
    /// Queued wake bytes are consumed on every poll so the socket stays armed
    /// for the next delivery; bytes without a pending delivery are residue.
    pub(super) fn poll_ready(&mut self, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        loop {
            match self
                .reader
                .poll_read_ready(context)
            {
                Poll::Pending => break,
                Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
                Poll::Ready(Ok(())) => {}
            }
            let mut bytes = [0; 64];
            loop {
                match self
                    .reader
                    .try_read(&mut bytes)
                {
                    Ok(0) => {
                        return Poll::Ready(Err(io::Error::new(
                            io::ErrorKind::UnexpectedEof,
                            "signal wake socket closed while handlers hold it",
                        )));
                    }
                    Ok(_) => {}
                    // WouldBlock clears the readiness the next poll re-registers.
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                    Err(error) => return Poll::Ready(Err(error)),
                }
            }
        }
        if self
            .shared
            .pending
            .swap(false, Ordering::AcqRel)
        {
            Poll::Ready(Ok(()))
        } else {
            Poll::Pending
        }
    }
}

impl SignalReceiver {
    /// Claims one role signal for the process and installs its counting
    /// handler, which wakes `wake` after every recorded delivery.
    ///
    /// A signal can be constructed only once per process, even after this owner
    /// is closed: the registry never restores the disposition it replaced. A
    /// failed construction also consumes the claim because registry
    /// registration errors do not specify whether the action was installed.
    pub(super) fn new(signum: i32, wake: &SignalWake) -> io::Result<Self> {
        Self::new_inner(signum, wake, None)
    }

    #[cfg(test)]
    fn new_with_probe(signum: i32, wake: &SignalWake, probe: HandlerProbe) -> io::Result<Self> {
        Self::new_inner(signum, wake, Some(probe))
    }

    fn new_inner(
        signum: i32,
        wake: &SignalWake,
        #[cfg(test)] probe: Option<HandlerProbe>,
        #[cfg(not(test))] _probe: Option<()>,
    ) -> io::Result<Self> {
        claim_signal(signum)?;

        let state = DeliveryState::new();
        #[cfg(test)]
        let state = DeliveryState {
            probe,
            ..state
        };
        let state = Arc::new(state);
        let handler_state = Arc::clone(&state);
        let wake = Arc::clone(&wake.shared);
        // SAFETY: the handler performs lock-free atomic operations and one
        // nonblocking write(2), all async-signal-safe; it does not allocate,
        // lock, use TLS, log, panic, clone, or drop. The registry saves and
        // restores errno around it.
        let registration = unsafe {
            register(signum, move || {
                // Count first: the role takes counts once it sees `pending`.
                handler_state.record();
                wake.pending
                    .store(true, Ordering::Release);
                // Only a full socket fails here, and a full socket already
                // holds a pending wake.
                let _ = rustix::io::write(&wake.writer, &[0]);
            })
        }?;

        Ok(Self {
            state,
            registration: Some(registration),
        })
    }

    pub(super) fn take_deliveries(&self) -> DeliveryCount {
        self.state
            .take()
    }

    /// Removes this component's handler. The process claim intentionally
    /// persists, so reuse for this signum fails.
    pub(super) fn close(&mut self) -> bool {
        self.registration
            .take()
            .is_none_or(unregister)
    }

    #[cfg(test)]
    pub(super) fn set_count_for_test(&self, count: usize) {
        self.state
            .count
            .store(count, Ordering::Relaxed);
    }

    #[cfg(test)]
    pub(super) fn count_for_test(&self) -> usize {
        self.state
            .count
            .load(Ordering::Acquire)
    }

    #[cfg(test)]
    fn state_weak_for_test(&self) -> std::sync::Weak<DeliveryState> {
        Arc::downgrade(&self.state)
    }
}

impl Drop for SignalReceiver {
    fn drop(&mut self) {
        let _removed = self.close();
    }
}

fn claim_signal(signum: i32) -> io::Result<()> {
    if !matches!(signum, SIGHUP | SIGINT | SIGUSR1 | SIGUSR2 | SIGTERM | SIGCHLD | SIGCONT | SIGWINCH) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "signal is not in the tmux role set"));
    }

    let bit = 1_u64 << signum;
    if CLAIMED_SIGNALS.fetch_or(bit, Ordering::AcqRel) & bit != 0 {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "signal receiver was already constructed in this process",
        ));
    }
    Ok(())
}

fn delivery_count_overflow() -> io::Error {
    io::Error::from_raw_os_error(crate::platform::libc_bindings::EOVERFLOW)
}

fn out_of_memory() -> io::Error {
    io::Error::from_raw_os_error(crate::platform::libc_bindings::ENOMEM)
}

#[cfg(test)]
#[derive(Clone)]
struct HandlerProbe {
    entered: Arc<AtomicBool>,
    release: Arc<AtomicBool>,
}

#[cfg(test)]
mod tests {
    use std::future::poll_fn;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::process::{Command, ExitStatus};
    use std::ptr;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use crate::platform::libc_bindings::{
        SIG_BLOCK, SIG_SETMASK, SIGCHLD, SIGCONT, SIGHUP, SIGTERM, SIGUSR1, SIGUSR2, getpid, kill, sigemptyset,
        sigfillset, sigprocmask, sigset_t,
    };
    use crate::runtime::build_current_thread;

    use super::*;

    const CHILD_TEST: &str = "runtime::signal::tests::signal_contract_child";
    const CHILD_TIMEOUT: Duration = Duration::from_secs(2);

    #[test]
    fn delivery_count_preserves_maximum_before_overflow() {
        let state = DeliveryState::new();

        state
            .count
            .store(usize::MAX - 1, Ordering::Relaxed);
        state.record();
        assert_eq!(
            state.take(),
            DeliveryCount {
                count: usize::MAX,
                overflowed: false,
            },
            "the maximum count is still a representable delivery batch"
        );

        state
            .count
            .store(usize::MAX, Ordering::Relaxed);
        state.record();
        assert_eq!(
            state.take(),
            DeliveryCount {
                count: usize::MAX,
                overflowed: true,
            },
            "recording beyond the maximum count must report overflow"
        );
    }

    struct SignalMaskGuard {
        previous: sigset_t,
        active: bool,
    }

    impl SignalMaskGuard {
        fn block_all() -> Self {
            let mut all = sigset_t {
                __val: [0; 16],
            };
            let mut previous = sigset_t {
                __val: [0; 16],
            };
            // SAFETY: `all` is a writable sigset output.
            assert_eq!(unsafe { sigfillset(&raw mut all) }, 0, "sigfillset failed");
            // SAFETY: both sigsets are live for this process-mask update.
            assert_eq!(unsafe { sigprocmask(SIG_BLOCK, &all, &raw mut previous) }, 0, "failed to block signals");
            Self {
                previous,
                active: true,
            }
        }

        fn restore(&mut self) {
            if !self.active {
                return;
            }
            assert_eq!(
                // SAFETY: `previous` was initialized by the successful block call.
                unsafe { sigprocmask(SIG_SETMASK, &self.previous, ptr::null_mut()) },
                0,
                "failed to restore signal mask"
            );
            self.active = false;
        }
    }

    impl Drop for SignalMaskGuard {
        fn drop(&mut self) {
            if self.active {
                // SAFETY: `previous` was initialized by the successful block call.
                let _result = unsafe { sigprocmask(SIG_SETMASK, &self.previous, ptr::null_mut()) };
            }
        }
    }

    fn new_run_root(case: &str) -> PathBuf {
        let output_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("_ref/tmp");
        assert!(output_root.is_dir(), "missing _ref/tmp test output root");
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock is before the Unix epoch")
            .as_nanos();
        let run_root = output_root.join(format!("wp7-signal-component-{case}-{}-{nonce}", std::process::id()));
        std::fs::create_dir(&run_root).expect("failed to create private signal run root");
        for directory in ["home", "tmp", "sockets", "evidence"] {
            std::fs::create_dir(run_root.join(directory))
                .unwrap_or_else(|error| panic!("failed to create private {directory}: {error}"));
        }
        run_root
    }

    fn private_child(case: &str) -> (ExitStatus, PathBuf) {
        let executable = std::env::current_exe().expect("missing current unit-test executable");
        let run_root = new_run_root(case);
        let mut command = Command::new("/usr/bin/prlimit");
        command
            .args([
                "--core=0",
                "--",
                "/usr/bin/timeout",
                "--signal=TERM",
                "--kill-after=2s",
                "5s",
                "/usr/bin/bwrap",
                "--unshare-all",
                "--die-with-parent",
                "--new-session",
                "--ro-bind",
                "/",
                "/",
                "--tmpfs",
                "/tmp",
                "--dir",
                "/tmp/work",
                "--bind",
            ])
            .arg(&run_root)
            .args([
                "/tmp/work",
                "--proc",
                "/proc",
                "--dev",
                "/dev",
                "--clearenv",
                "--setenv",
                "PATH",
                "/bin:/usr/bin",
                "--setenv",
                "HOME",
                "/tmp/work/home",
                "--setenv",
                "TMPDIR",
                "/tmp/work/tmp",
                "--setenv",
                "TMUX_TMPDIR",
                "/tmp/work/sockets",
                "--setenv",
                "SOMA_WP7_SIGNAL_CASE",
                case,
                "--chdir",
                "/tmp/work",
            ]);
        if case == "blocked-three" {
            command.args(["--setenv", "SOMA_WP7_PREBLOCK", "12"]);
        }
        let status = command
        .arg("/usr/bin/python3")
        .args([
            "-c",
            "import os, signal, sys; blocked = os.environ.get('SOMA_WP7_PREBLOCK'); blocked and signal.pthread_sigmask(signal.SIG_BLOCK, {int(blocked)}); os.execv(sys.argv[1], sys.argv[1:])",
        ])
        .arg(executable)
        .args(["--exact", CHILD_TEST, "--nocapture", "--test-threads=1"])
        .status()
        .unwrap_or_else(|error| panic!("failed to launch private {case} test: {error}"));
        std::fs::write(run_root.join("evidence/status.txt"), format!("case={case}\nstatus={status}\n"))
            .expect("failed to write private child status");
        (status, run_root)
    }

    #[test]
    fn signal_contracts_run_in_fresh_sandboxes() {
        for case in [
            "unblocked-three",
            "blocked-three",
            "simultaneous-residual",
            "sigchld-not-counted",
            "overflow",
            "lifecycle-scope",
            "inflight-unregister",
        ] {
            let (status, run_root) = private_child(case);
            assert!(
                status.success(),
                "private {case} test failed with {status}; run root: {}",
                run_root.display()
            );
        }
    }

    #[test]
    fn signal_contract_child() -> io::Result<()> {
        let Some(case) = std::env::var_os("SOMA_WP7_SIGNAL_CASE") else {
            return Ok(());
        };
        match case
            .to_str()
            .expect("signal case name is not UTF-8")
        {
            "unblocked-three" => unblocked_three_deliveries_are_counted(),
            "blocked-three" => blocked_standard_signals_coalesce_once(),
            "simultaneous-residual" => simultaneous_wakes_and_residual_zero_are_accounted(),
            "sigchld-not-counted" => sigchld_wakes_without_counting(),
            "overflow" => overflow_is_saturated_and_observable(),
            "lifecycle-scope" => lifecycle_is_process_scoped_and_idempotent(),
            "inflight-unregister" => inflight_unregister_keeps_state_alive(),
            unknown => panic!("unknown signal case: {unknown}"),
        }
    }

    fn raise_self(signum: i32) {
        // SAFETY: the private test child sends a valid signal to its own live pid.
        assert_eq!(unsafe { kill(getpid(), signum) }, 0, "failed to deliver signal {signum} to private child");
    }

    fn deliver_counted(receiver: &SignalReceiver, signum: i32, expected_count: usize) -> io::Result<()> {
        raise_self(signum);
        let deadline = Instant::now() + CHILD_TIMEOUT;
        // kill targets the process and can return before another harness thread has
        // run the handler. Observe each delivery without consuming the wake.
        while receiver
            .state
            .count
            .load(Ordering::Acquire)
            < expected_count
        {
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("signal {signum} did not reach delivery {expected_count}"),
                ));
            }
            std::thread::yield_now();
        }
        Ok(())
    }

    async fn wait_ready(wake: &mut SignalWake) -> io::Result<()> {
        tokio::time::timeout(CHILD_TIMEOUT, poll_fn(|context| wake.poll_ready(context)))
            .await
            .map_err(|error| io::Error::new(io::ErrorKind::TimedOut, error))?
    }

    fn unblocked_three_deliveries_are_counted() -> io::Result<()> {
        let runtime = build_current_thread()?;
        runtime.block_on(async {
            let mut wake = SignalWake::new()?;
            let receiver = SignalReceiver::new(SIGUSR2, &wake)?;
            for count in 1..=3 {
                deliver_counted(&receiver, SIGUSR2, count)?;
            }
            wait_ready(&mut wake).await?;
            let delivered = receiver.take_deliveries();
            assert_eq!(
                delivered,
                DeliveryCount {
                    count: 3,
                    overflowed: false
                }
            );
            assert_eq!(delivered.count % 2, 1, "three SIGUSR2 toggles lost odd parity");
            Ok(())
        })
    }

    fn blocked_standard_signals_coalesce_once() -> io::Result<()> {
        assert_eq!(std::env::var("SOMA_WP7_PREBLOCK").as_deref(), Ok("12"));
        let runtime = build_current_thread()?;
        runtime.block_on(async {
            let mut wake = SignalWake::new()?;
            let receiver = SignalReceiver::new(SIGUSR2, &wake)?;
            for _ in 0..3 {
                raise_self(SIGUSR2);
            }
            let mut empty = sigset_t {
                __val: [0; 16],
            };
            // SAFETY: `empty` is a writable sigset output.
            assert_eq!(unsafe { sigemptyset(&raw mut empty) }, 0, "sigemptyset failed");
            assert_eq!(
                // SAFETY: `empty` was initialized by the successful call above.
                unsafe { sigprocmask(SIG_SETMASK, &empty, ptr::null_mut()) },
                0,
                "failed to release the inherited blocked signal"
            );

            wait_ready(&mut wake).await?;
            assert_eq!(
                receiver.take_deliveries(),
                DeliveryCount {
                    count: 1,
                    overflowed: false
                },
                "POSIX pending-set coalescing did not reduce three blocked raises to one delivery"
            );
            Ok(())
        })
    }

    fn simultaneous_wakes_and_residual_zero_are_accounted() -> io::Result<()> {
        let runtime = build_current_thread()?;
        runtime.block_on(async {
            let mut wake = SignalWake::new()?;
            let hup = SignalReceiver::new(SIGHUP, &wake)?;
            let usr2 = SignalReceiver::new(SIGUSR2, &wake)?;
            deliver_counted(&usr2, SIGUSR2, 1)?;
            deliver_counted(&hup, SIGHUP, 1)?;
            deliver_counted(&usr2, SIGUSR2, 2)?;

            wait_ready(&mut wake).await?;
            assert_eq!(
                hup.take_deliveries()
                    .count,
                1
            );
            assert_eq!(
                usr2.take_deliveries()
                    .count,
                2
            );

            for count in 1..=3 {
                deliver_counted(&usr2, SIGUSR2, count)?;
            }
            assert_eq!(
                usr2.take_deliveries(),
                DeliveryCount {
                    count: 3,
                    overflowed: false
                },
                "completed deliveries were lost before the wake was consumed"
            );
            wait_ready(&mut wake).await?;
            assert_eq!(
                usr2.take_deliveries(),
                DeliveryCount::default(),
                "a residual wake must be accepted without manufacturing deliveries"
            );
            Ok(())
        })
    }

    fn sigchld_wakes_without_counting() -> io::Result<()> {
        let runtime = build_current_thread()?;
        runtime.block_on(async {
            let mut receivers = RoleSignalReceivers::install()?;
            for expected in 1..=3 {
                raise_self(SIGCHLD);
                let deadline = Instant::now() + CHILD_TIMEOUT;
                while receivers.delivery_count_for_test(SIGCHLD) < expected {
                    if Instant::now() >= deadline {
                        return Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            format!("SIGCHLD did not reach delivery {expected}"),
                        ));
                    }
                    std::thread::yield_now();
                }
            }
            tokio::time::timeout(CHILD_TIMEOUT, poll_fn(|context| receivers.poll_progress(context)))
                .await
                .map_err(|error| io::Error::new(io::ErrorKind::TimedOut, error))??;
            let mut dispatched = Vec::new();
            receivers.dispatch_bounded(usize::MAX, |signum| dispatched.push(signum));
            assert_eq!(dispatched, [SIGCHLD], "three SIGCHLD deliveries must dispatch once");
            Ok(())
        })
    }

    fn overflow_is_saturated_and_observable() -> io::Result<()> {
        let runtime = build_current_thread()?;
        runtime.block_on(async {
            let mut wake = SignalWake::new()?;
            let receiver = SignalReceiver::new(SIGTERM, &wake)?;
            receiver.set_count_for_test(usize::MAX);
            raise_self(SIGTERM);
            wait_ready(&mut wake).await?;
            assert_eq!(
                receiver.take_deliveries(),
                DeliveryCount {
                    count: usize::MAX,
                    overflowed: true
                }
            );
            assert_eq!(receiver.take_deliveries(), DeliveryCount::default());
            Ok(())
        })
    }

    fn lifecycle_is_process_scoped_and_idempotent() -> io::Result<()> {
        let runtime = build_current_thread()?;
        runtime.block_on(async {
            let wake = SignalWake::new()?;
            let mut receiver = SignalReceiver::new(SIGCONT, &wake)?;
            let state = receiver.state_weak_for_test();
            assert!(receiver.close(), "owned registry action was not removed");
            assert!(receiver.close(), "second close was not idempotent");
            drop(receiver);
            assert!(
                state
                    .upgrade()
                    .is_none(),
                "counter state leaked after unregister"
            );

            let error = match SignalReceiver::new(SIGCONT, &wake) {
                Ok(_) => panic!("a closed role signal was constructed a second time"),
                Err(error) => error,
            };
            assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
            Ok(())
        })
    }

    fn inflight_unregister_keeps_state_alive() -> io::Result<()> {
        let entered = Arc::new(AtomicBool::new(false));
        let release = Arc::new(AtomicBool::new(false));
        let probe = HandlerProbe {
            entered: Arc::clone(&entered),
            release: Arc::clone(&release),
        };
        let runtime = build_current_thread()?;
        let mut controller_mask = SignalMaskGuard::block_all();
        let (_wake, receiver) = runtime.block_on(async {
            let wake = SignalWake::new()?;
            let receiver = SignalReceiver::new_with_probe(SIGUSR1, &wake, probe)?;
            Ok::<_, io::Error>((wake, receiver))
        })?;
        let state = receiver.state_weak_for_test();

        let sender = std::thread::spawn(|| {
            let mut empty = sigset_t {
                __val: [0; 16],
            };
            // SAFETY: `empty` is a writable sigset output.
            assert_eq!(unsafe { sigemptyset(&raw mut empty) }, 0, "sigemptyset failed");
            assert_eq!(
                // SAFETY: `empty` was initialized by the successful call above.
                unsafe { sigprocmask(SIG_SETMASK, &empty, ptr::null_mut()) },
                0,
                "sender failed to unblock signals"
            );
            raise_self(SIGUSR1);
        });
        wait_for_atomic(&entered, "signal handler did not enter")?;

        let (finished_tx, finished_rx) = mpsc::channel();
        let unregister = std::thread::spawn(move || {
            drop(receiver);
            finished_tx
                .send(())
                .expect("failed to report unregister completion");
        });
        assert_eq!(
            finished_rx.recv_timeout(Duration::from_millis(25)),
            Err(RecvTimeoutError::Timeout),
            "unregister returned while the fixed registry snapshot was still borrowed"
        );

        // The controller always releases the atomics-only handler before joining;
        // the outer private-child timeout hard-kills this namespace if teardown wedges.
        release.store(true, Ordering::Release);
        sender
            .join()
            .expect("signal sender panicked");
        finished_rx
            .recv_timeout(CHILD_TIMEOUT)
            .map_err(|error| io::Error::new(io::ErrorKind::TimedOut, error))?;
        unregister
            .join()
            .expect("unregister thread panicked");
        controller_mask.restore();
        assert!(
            state
                .upgrade()
                .is_none(),
            "counter state outlived successful unregister"
        );
        Ok(())
    }

    fn wait_for_atomic(flag: &AtomicBool, timeout_message: &str) -> io::Result<()> {
        let deadline = Instant::now() + CHILD_TIMEOUT;
        while !flag.load(Ordering::Acquire) {
            if Instant::now() >= deadline {
                return Err(io::Error::new(io::ErrorKind::TimedOut, timeout_message));
            }
            std::thread::yield_now();
        }
        Ok(())
    }
}
