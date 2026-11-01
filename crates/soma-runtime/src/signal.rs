//! Role signal delivery: counting handlers that share one wake socket.
//!
//! Every handler records its own delivery and then writes one byte to a
//! nonblocking socket pair whose read end the role driver polls. One readiness
//! check per driver wake replaces polling a Tokio listener per signal.
#![allow(unsafe_code, reason = "audited OS boundary; every unsafe block carries `// SAFETY:`")]

use std::collections::VecDeque;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream as StdUnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::task::{Context, Poll};

use rustix::io as rustix_io;
use rustix::process::Signal;
use signal_hook_registry::{SigId, register, unregister};
use tokio::net::UnixStream;

/// The role's view of all signal handlers. `pending` makes a recorded delivery
/// visible to the very next poll; the socket only wakes a sleeping role, since
/// the reactor sees its bytes one turn later. The handlers keep the write end,
/// so it closes once the last one is unregistered.
struct SignalWake {
    reader: UnixStream,
    shared: Arc<WakeShared>,
}

/// What every role signal handler shares: it records its own delivery, then
/// raises `pending` and writes one byte to `writer`.
struct WakeShared {
    pending: AtomicBool,
    writer: OwnedFd,
}

impl SignalWake {
    /// Own both ends of a nonblocking socketpair and register its read end with the active Tokio runtime.
    /// Socket creation, flag-setting, and Tokio conversion errors propagate and drop acquired endpoints.
    fn new() -> io::Result<Self> {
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
    /// Readiness/read failures propagate, including unexpected EOF while handlers own the writer.
    fn poll_ready(&mut self, context: &mut Context<'_>) -> Poll<io::Result<()>> {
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

static CLAIMED_SIGNALS: AtomicU64 = AtomicU64::new(0);

/// One signal number paired with the receiver that owns its handler registration.
/// Its position in the caller's source list supplies collection order, not OS arrival order.
struct SignalSource {
    signum: i32,
    receiver: SignalReceiver,
}

/// Owner of one registered counting handler and its shared delivery state.
/// Close/drop unregisters this handler but deliberately never releases the process-wide signal claim;
/// the registry's replaced disposition is not restored by this receiver.
struct SignalReceiver {
    state: Arc<DeliveryState>,
    registration: Option<SigId>,
}

/// Handler deliveries collected since the previous drain, with a separate saturation flag.
/// Counts represent completed handler calls, not signals coalesced by the OS while blocked.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct DeliveryCount {
    count: usize,
    overflowed: bool,
}

/// Atomic per-signal counters shared by the handler and its role-thread consumer.
/// The handler saturates rather than wrapping, and the consumer independently drains count and overflow.
struct DeliveryState {
    count: AtomicUsize,
    overflowed: AtomicBool,
}

impl DeliveryState {
    /// Start with no completed handler calls and no recorded overflow.
    fn new() -> Self {
        Self {
            count: AtomicUsize::new(0),
            overflowed: AtomicBool::new(false),
        }
    }

    /// Record one handler call with lock-free atomics, latching overflow instead of wrapping at the maximum.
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
    }

    /// Drain the count and overflow flag with separate atomic exchanges for the role consumer.
    /// Deliveries arriving during the drain may contribute to this drain or a later one.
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

impl SignalReceiver {
    /// Claims one caller-selected signal for the process and installs its counting
    /// handler, which wakes `wake` after every recorded delivery.
    ///
    /// A signal can be constructed only once per process, even after this owner
    /// is closed: the registry never restores the disposition it replaced. A
    /// failed construction also consumes the claim because registry
    /// registration errors do not specify whether the action was installed.
    fn new(signum: i32, signals: &[i32], wake: &SignalWake) -> io::Result<Self> {
        claim_signal(signum, signals)?;

        let state = Arc::new(DeliveryState::new());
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
                let _ = rustix_io::write(&wake.writer, &[0]);
            })
        }?;

        Ok(Self {
            state,
            registration: Some(registration),
        })
    }

    /// Drain this handler's counters without consuming wake bytes or unregistering it.
    fn take_deliveries(&self) -> DeliveryCount {
        self.state
            .take()
    }

    /// Removes this component's handler. The process claim intentionally
    /// persists, so reuse for this signum fails.
    /// Returns the registry's unregister result, or true if already closed.
    fn close(&mut self) -> bool {
        self.registration
            .take()
            .is_none_or(unregister)
    }
}

impl Drop for SignalReceiver {
    /// Attempt handler removal on owner drop without releasing its permanent process claim.
    fn drop(&mut self) {
        let _removed = self.close();
    }
}

/// Permanently claim a caller-selected signal before installing its handler.
/// Unsupported numbers return `InvalidInput`; any prior claim returns `AlreadyExists`,
/// including claims consumed by failed installation or an already closed receiver.
fn claim_signal(signum: i32, signals: &[i32]) -> io::Result<()> {
    if !signals.contains(&signum) || !(1..64).contains(&signum) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "signal is not in the supported signal set"));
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

/// The caller's unique installed signal receivers and undispatched facts.
/// Counts survive bounded dispatch turns; SIGCHLD is a reaper wake rather than a counted callback.
/// Dropping this owner releases handlers and wake-socket ownership, not permanent process claims.
///
/// # Examples
///
/// This example runs in a separate process because signal claims are process-wide:
///
/// ```standalone_crate
/// use soma_runtime::signal::SignalReceivers;
/// use rustix::process::Signal;
///
/// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
/// # let _context = runtime.enter();
/// const ROLE_SIGNALS: [i32; 1] = [Signal::USR1.as_raw()];
/// let mut signals = SignalReceivers::install(&ROLE_SIGNALS).unwrap();
/// let mut dispatched = Vec::new();
/// assert_eq!(signals.dispatch_bounded(8, |signum| dispatched.push(signum)), 0);
/// assert!(dispatched.is_empty());
/// ```
pub struct SignalReceivers {
    wake: SignalWake,
    sources: Vec<SignalSource>,
    outstanding: Box<[usize]>,
    queued: Box<[bool]>,
    ready: VecDeque<usize>,
}

impl SignalReceivers {
    /// Installs each caller-selected receiver exactly once inside the active runtime.
    /// Source order is dispatch order; signal numbers must fit the process-wide 64-bit claim set.
    /// Socket setup, duplicate claims, and handler registration errors propagate; partial
    /// installation drops completed receivers but does not roll back consumed process claims.
    ///
    /// # Examples
    ///
    /// A signal cannot be installed again, even after its first owner is dropped:
    ///
    /// ```standalone_crate
    /// use soma_runtime::signal::SignalReceivers;
    /// use rustix::process::Signal;
    /// use std::io::ErrorKind;
    ///
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _context = runtime.enter();
    /// const SIGNALS: &[i32] = &[Signal::USR1.as_raw()];
    /// let signals = SignalReceivers::install(SIGNALS).unwrap();
    /// drop(signals);
    /// assert!(matches!(
    ///     SignalReceivers::install(SIGNALS),
    ///     Err(error) if error.kind() == ErrorKind::AlreadyExists
    /// ));
    /// ```
    pub fn install(signals: &'static [i32]) -> io::Result<Self> {
        let wake = SignalWake::new()?;
        let mut sources = Vec::with_capacity(signals.len());
        let ready = VecDeque::with_capacity(signals.len());
        for &signum in signals {
            sources.push(SignalSource {
                signum,
                receiver: SignalReceiver::new(signum, signals, &wake)?,
            });
        }

        Ok(Self {
            wake,
            sources,
            outstanding: vec![0; signals.len()].into_boxed_slice(),
            queued: vec![false; signals.len()].into_boxed_slice(),
            ready,
        })
    }

    /// Collects completed handler deliveries without collapsing counted facts.
    /// Wake bytes drain before counts are taken; SIGCHLD alone coalesces to one reaper wake.
    /// Wake I/O errors and counter overflow propagate, while an already queued dispatch stays ready.
    ///
    /// # Examples
    ///
    /// Polling collects a delivery but leaves it ready until dispatch:
    ///
    /// ```standalone_crate
    /// use soma_runtime::signal::SignalReceivers;
    /// use nix::sys::signal::{Signal as NixSignal, raise};
    /// use rustix::process::Signal;
    /// use std::task::{Context, Poll, Waker};
    ///
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _context = runtime.enter();
    /// const ROLE_SIGNALS: [i32; 1] = [Signal::USR1.as_raw()];
    /// let mut signals = SignalReceivers::install(&ROLE_SIGNALS).unwrap();
    /// let mut context = Context::from_waker(Waker::noop());
    /// assert!(signals.poll_progress(&mut context).is_pending());
    /// # let mut unblocked = nix::sys::signal::SigSet::empty();
    /// # unblocked.add(NixSignal::SIGUSR1);
    /// # unblocked.thread_unblock().unwrap();
    /// raise(NixSignal::SIGUSR1).unwrap();
    /// assert!(matches!(signals.poll_progress(&mut context), Poll::Ready(Ok(()))));
    /// assert!(matches!(signals.poll_progress(&mut context), Poll::Ready(Ok(()))));
    /// assert_eq!(signals.dispatch_bounded(1, |signum| assert_eq!(signum, Signal::USR1.as_raw())), 1);
    /// ```
    pub fn poll_progress(&mut self, context: &mut Context<'_>) -> Poll<io::Result<()>> {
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
            let calls = if source.signum == Signal::CHILD.as_raw() {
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
    /// Calls the synchronous callback once per counted fact; a partially served source moves
    /// to the queue tail. This dispatch does not itself reap children or poll new deliveries.
    ///
    /// # Examples
    ///
    /// Completed handler calls survive a turn's dispatch limit:
    ///
    /// ```standalone_crate
    /// use soma_runtime::signal::SignalReceivers;
    /// use nix::sys::signal::{Signal as NixSignal, raise};
    /// use rustix::process::Signal;
    /// # use std::task::{Context, Poll, Waker};
    ///
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _context = runtime.enter();
    /// const ROLE_SIGNALS: [i32; 1] = [Signal::USR1.as_raw()];
    /// let mut signals = SignalReceivers::install(&ROLE_SIGNALS).unwrap();
    /// # let mut unblocked = nix::sys::signal::SigSet::empty();
    /// # unblocked.add(NixSignal::SIGUSR1);
    /// # unblocked.thread_unblock().unwrap();
    /// for _ in 0..3 {
    ///     raise(NixSignal::SIGUSR1).unwrap();
    /// }
    /// # let mut context = Context::from_waker(Waker::noop());
    /// # assert!(matches!(signals.poll_progress(&mut context), Poll::Ready(Ok(()))));
    /// let mut dispatched = Vec::new();
    /// assert_eq!(signals.dispatch_bounded(0, |signum| dispatched.push(signum)), 0);
    /// assert_eq!(signals.dispatch_bounded(2, |signum| dispatched.push(signum)), 2);
    /// assert_eq!(dispatched, [Signal::USR1.as_raw(); 2]);
    /// assert_eq!(signals.dispatch_bounded(2, |signum| dispatched.push(signum)), 1);
    /// assert_eq!(dispatched, [Signal::USR1.as_raw(); 3]);
    /// assert_eq!(signals.dispatch_bounded(2, |signum| dispatched.push(signum)), 0);
    /// ```
    pub fn dispatch_bounded(&mut self, limit: usize, mut dispatch: impl FnMut(i32)) -> usize {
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
}

fn delivery_count_overflow() -> io::Error {
    io::Error::from(rustix_io::Errno::OVERFLOW)
}

#[cfg(test)]
mod tests {
    use std::{env, fs, process, thread};

    use soma_test_harness::child_test;
    use tokio::time;
    mod delivery_state {
        use super::super::{DeliveryCount, DeliveryState, Ordering};

        mod os_contract {
            use super::{DeliveryCount, DeliveryState};

            /// Given successive delivery batches, when drained, then no count leaks into the following batch.
            #[test]
            fn delivery_batches_reset_without_losing_later_deliveries() {
                // Given
                let state = DeliveryState::new();
                state.record();
                state.record();

                // When / Then
                assert_eq!(
                    state.take(),
                    DeliveryCount {
                        count: 2,
                        overflowed: false
                    }
                );
                state.record();
                assert_eq!(
                    state.take(),
                    DeliveryCount {
                        count: 1,
                        overflowed: false
                    }
                );
                assert_eq!(
                    state.take(),
                    DeliveryCount {
                        count: 0,
                        overflowed: false
                    }
                );
            }
        }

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
                    overflowed: false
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
                    overflowed: true
                },
                "recording beyond the maximum count must report overflow"
            );
        }
    }

    use std::future::poll_fn;
    use std::io;
    use std::path::PathBuf;
    use std::process::{Command, ExitStatus};
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use nix::sys::signal::SigSet;

    use super::*;
    use crate::runtime_startup::build_current_thread;

    const SIGNALS: [i32; 8] = [
        Signal::HUP.as_raw(),
        Signal::INT.as_raw(),
        Signal::USR1.as_raw(),
        Signal::USR2.as_raw(),
        Signal::TERM.as_raw(),
        Signal::CHILD.as_raw(),
        Signal::CONT.as_raw(),
        Signal::WINCH.as_raw(),
    ];

    mod os_contract {
        use super::*;

        /// Given delivery overflow, when exposed as an I/O error, then the original errno is preserved.
        #[test]
        fn resource_errors_keep_os_error_numbers() {
            // When / Then
            assert_eq!(delivery_count_overflow().raw_os_error(), Some(75));
        }

        /// Given a signal outside the caller's set, when claimed, then it is rejected without registration.
        #[test]
        fn unselected_signals_are_rejected() {
            // Given
            for signum in [-1, 0, Signal::KILL.as_raw(), Signal::PIPE.as_raw(), i32::MAX] {
                // When / Then
                assert_eq!(
                    claim_signal(signum, &SIGNALS)
                        .unwrap_err()
                        .kind(),
                    io::ErrorKind::InvalidInput
                );
            }
        }
    }

    const CHILD_TEST: &str = "signal::tests::signal_contract_child";
    const CHILD_TIMEOUT: Duration = Duration::from_secs(2);

    fn new_run_root(case: &str) -> PathBuf {
        let output_root = child_test::repo_root().join("_ref/tmp");
        assert!(output_root.is_dir(), "missing _ref/tmp test output root");
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock is before the Unix epoch")
            .as_nanos();
        let run_root = output_root.join(format!("wp7-signal-component-{case}-{}-{nonce}", process::id()));
        fs::create_dir(&run_root).expect("failed to create private signal run root");
        for directory in ["home", "tmp", "sockets", "evidence"] {
            fs::create_dir(run_root.join(directory))
                .unwrap_or_else(|error| panic!("failed to create private {directory}: {error}"));
        }
        run_root
    }

    fn private_child(case: &str) -> (ExitStatus, PathBuf) {
        let executable = env::current_exe().expect("missing current unit-test executable");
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
        let output = command
        .arg("/usr/bin/python3")
        .args([
            "-c",
            "import os, signal, sys; blocked = os.environ.get('SOMA_WP7_PREBLOCK'); blocked and signal.pthread_sigmask(signal.SIG_BLOCK, {int(blocked)}); os.execv(sys.argv[1], sys.argv[1:])",
        ])
        .arg(executable)
        .args(["--exact", CHILD_TEST, "--nocapture", "--test-threads=1"])
        .output()
        .unwrap_or_else(|error| panic!("failed to launch private {case} test: {error}"));
        eprintln!("{}", String::from_utf8_lossy(&output.stdout));
        eprintln!("{}", String::from_utf8_lossy(&output.stderr));
        child_test::assert_one_test_ran(CHILD_TEST, &output.stdout, &output.stderr);
        fs::write(run_root.join("evidence/status.txt"), format!("case={case}\nstatus={}\n", output.status))
            .expect("failed to write private child status");
        (output.status, run_root)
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
            "concurrent-ready",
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
        use std::env;
        let Some(case) = env::var_os("SOMA_WP7_SIGNAL_CASE") else {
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
            "concurrent-ready" => concurrent_ready_polls_find_recorded_deliveries(),
            unknown => panic!("unknown signal case: {unknown}"),
        }
    }

    fn raise_self(signum: i32) {
        use rustix::process::{Pid, Signal, kill_process};

        let signal = Signal::from_named_raw(signum).expect("invalid private-child signal");
        let this = Pid::from_raw(process::id().cast_signed()).expect("a process id is positive");
        kill_process(this, signal)
            .unwrap_or_else(|error| panic!("failed to deliver signal {signum} to private child: {error}"));
    }

    /// Thread-directed raises complete the handler before returning, preventing batch coalescing.
    fn deliver_counted(signum: i32, count: usize) {
        use nix::sys::signal::{Signal, raise};

        let signal = Signal::try_from(signum).expect("invalid private-child signal");
        for _ in 0..count {
            raise(signal).expect("failed to deliver counted signal");
        }
    }

    async fn wait_ready(wake: &mut SignalWake) -> io::Result<()> {
        time::timeout(CHILD_TIMEOUT, poll_fn(|context| wake.poll_ready(context)))
            .await
            .map_err(|error| io::Error::new(io::ErrorKind::TimedOut, error))?
    }

    fn unblocked_three_deliveries_are_counted() -> io::Result<()> {
        let runtime = build_current_thread()?;
        runtime.block_on(async {
            let mut wake = SignalWake::new()?;
            let receiver = SignalReceiver::new(Signal::USR2.as_raw(), &SIGNALS, &wake)?;
            deliver_counted(Signal::USR2.as_raw(), 3);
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
        assert_eq!(env::var("SOMA_WP7_PREBLOCK").as_deref(), Ok("12"));
        let runtime = build_current_thread()?;
        runtime.block_on(async {
            let mut wake = SignalWake::new()?;
            let receiver = SignalReceiver::new(Signal::USR2.as_raw(), &SIGNALS, &wake)?;
            for _ in 0..3 {
                raise_self(Signal::USR2.as_raw());
            }
            SigSet::empty()
                .thread_set_mask()
                .expect("failed to release the inherited blocked signal");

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
            let hup = SignalReceiver::new(Signal::HUP.as_raw(), &SIGNALS, &wake)?;
            let usr2 = SignalReceiver::new(Signal::USR2.as_raw(), &SIGNALS, &wake)?;
            deliver_counted(Signal::USR2.as_raw(), 1);
            deliver_counted(Signal::HUP.as_raw(), 1);
            deliver_counted(Signal::USR2.as_raw(), 1);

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

            deliver_counted(Signal::USR2.as_raw(), 3);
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
            let mut receivers = SignalReceivers::install(&SIGNALS)?;
            deliver_counted(Signal::CHILD.as_raw(), 3);
            time::timeout(CHILD_TIMEOUT, poll_fn(|context| receivers.poll_progress(context)))
                .await
                .map_err(|error| io::Error::new(io::ErrorKind::TimedOut, error))??;
            let mut dispatched = Vec::new();
            assert_eq!(receivers.dispatch_bounded(usize::MAX, |signum| dispatched.push(signum)), 1);
            assert_eq!(dispatched, [Signal::CHILD.as_raw()], "three SIGCHLD deliveries must dispatch once");
            assert_eq!(receivers.dispatch_bounded(usize::MAX, |signum| panic!("extra signal {signum}")), 0);
            Ok(())
        })
    }

    fn overflow_is_saturated_and_observable() -> io::Result<()> {
        let runtime = build_current_thread()?;
        runtime.block_on(async {
            let mut wake = SignalWake::new()?;
            let receiver = SignalReceiver::new(Signal::TERM.as_raw(), &SIGNALS, &wake)?;
            receiver
                .state
                .count
                .store(usize::MAX, Ordering::Relaxed);
            deliver_counted(Signal::TERM.as_raw(), 1);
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
            let mut wake = SignalWake::new()?;
            let mut receiver = SignalReceiver::new(Signal::CONT.as_raw(), &SIGNALS, &wake)?;
            let state = Arc::downgrade(&receiver.state);
            deliver_counted(Signal::CONT.as_raw(), 1);
            wait_ready(&mut wake).await?;
            assert_eq!(
                receiver.take_deliveries(),
                DeliveryCount {
                    count: 1,
                    overflowed: false
                }
            );
            assert!(receiver.close(), "owned registry action was not removed");
            assert!(receiver.close(), "second close was not idempotent");
            deliver_counted(Signal::CONT.as_raw(), 1);
            assert_eq!(
                receiver.take_deliveries(),
                DeliveryCount::default(),
                "closed receiver recorded a signal"
            );
            drop(receiver);
            assert!(
                state
                    .upgrade()
                    .is_none(),
                "counter state leaked after unregister"
            );

            let error = match SignalReceiver::new(Signal::CONT.as_raw(), &SIGNALS, &wake) {
                Ok(_) => panic!("a closed role signal was constructed a second time"),
                Err(error) => error,
            };
            assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
            Ok(())
        })
    }

    /// Given concurrent real deliveries, when the wake is ready, then its count is already visible.
    fn concurrent_ready_polls_find_recorded_deliveries() -> io::Result<()> {
        // Given
        const DELIVERIES: usize = 128;
        let runtime = build_current_thread()?;
        runtime.block_on(async {
            let mut wake = SignalWake::new()?;
            let receiver = SignalReceiver::new(Signal::USR1.as_raw(), &SIGNALS, &wake)?;
            let (consumed_tx, consumed_rx) = mpsc::channel();
            let sender = thread::spawn(move || {
                SigSet::empty()
                    .thread_set_mask()
                    .expect("sender failed to unblock signals");
                for _ in 0..DELIVERIES {
                    deliver_counted(Signal::USR1.as_raw(), 1);
                    // Do not send the next signal until the previous wake and count are consumed.
                    consumed_rx
                        .recv_timeout(CHILD_TIMEOUT)
                        .expect("ready poll did not consume the delivery");
                }
            });

            // When / Then: polling races the handler, rather than waiting for raise to return.
            for delivery in 1..=DELIVERIES {
                wait_ready(&mut wake).await?;
                assert_eq!(
                    receiver.take_deliveries(),
                    DeliveryCount {
                        count: 1,
                        overflowed: false
                    },
                    "ready wake {delivery} did not expose its recorded count"
                );
                consumed_tx
                    .send(())
                    .expect("signal sender stopped early");
            }
            sender
                .join()
                .expect("signal sender panicked");
            assert_eq!(receiver.take_deliveries(), DeliveryCount::default());
            Ok(())
        })
    }
}
