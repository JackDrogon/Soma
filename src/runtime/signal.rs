//! Role signal delivery: counting handlers that share one wake socket.
//!
//! Every handler records its own delivery and then writes one byte to a
//! nonblocking socket pair whose read end the role driver polls. One readiness
//! check per driver wake replaces polling a Tokio listener per signal.

use std::collections::VecDeque;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream as StdUnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::task::{Context, Poll};

use core::ffi::c_int;

use signal_hook_registry::{SigId, register, unregister};
use tokio::net::UnixStream;

use crate::platform::libc_bindings::{
    SIGCHLD, SIGCONT, SIGHUP, SIGINT, SIGTERM, SIGUSR1, SIGUSR2, SIGWINCH,
};

static CLAIMED_SIGNALS: AtomicU64 = AtomicU64::new(0);
pub(crate) const ROLE_SIGNALS: [c_int; 8] = [
    SIGHUP, SIGINT, SIGUSR1, SIGUSR2, SIGTERM, SIGCHLD, SIGCONT, SIGWINCH,
];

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
    signum: c_int,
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
        match self.wake.poll_ready(context) {
            Poll::Ready(Ok(())) => {}
            Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
            Poll::Pending if self.ready.is_empty() => return Poll::Pending,
            Poll::Pending => return Poll::Ready(Ok(())),
        }
        // The wake bytes are consumed before the counts are taken, so a
        // delivery that lands in between leaves a byte for the next poll.
        for index in 0..self.sources.len() {
            let source = &mut self.sources[index];
            let delivered = source.receiver.take_deliveries();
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
                self.ready.push_back(index);
            }
        }

        if self.ready.is_empty() {
            Poll::Pending
        } else {
            Poll::Ready(Ok(()))
        }
    }

    /// Dispatches at most `limit` facts, retaining the remainder in role order.
    pub(crate) fn dispatch_bounded(
        &mut self,
        limit: usize,
        mut dispatch: impl FnMut(c_int),
    ) -> usize {
        let mut dispatched = 0;
        while dispatched < limit {
            let Some(index) = self.ready.pop_front() else {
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
                self.ready.push_back(index);
            }
        }
        dispatched
    }

    #[cfg(test)]
    pub(crate) fn has_pending(&self) -> bool {
        !self.ready.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn delivery_count_for_test(&self, signum: c_int) -> usize {
        let index = self
            .sources
            .iter()
            .position(|source| source.signum == signum)
            .expect("signal is outside the role set");
        self.outstanding[index].saturating_add(self.sources[index].receiver.count_for_test())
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
        let mut current = self.count.load(Ordering::Relaxed);
        loop {
            if current == usize::MAX {
                self.overflowed.store(true, Ordering::Release);
                break;
            }
            match self.count.compare_exchange_weak(
                current,
                current + 1,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(observed) => current = observed,
            }
        }

        #[cfg(test)]
        if let Some(probe) = &self.probe {
            probe.entered.store(true, Ordering::Release);
            while !probe.release.load(Ordering::Acquire) {
                std::hint::spin_loop();
            }
        }
    }

    fn take(&self) -> DeliveryCount {
        DeliveryCount {
            count: self.count.swap(0, Ordering::AcqRel),
            overflowed: self.overflowed.swap(false, Ordering::AcqRel),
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
            match self.reader.poll_read_ready(context) {
                Poll::Pending => break,
                Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
                Poll::Ready(Ok(())) => {}
            }
            let mut bytes = [0; 64];
            loop {
                match self.reader.try_read(&mut bytes) {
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
        if self.shared.pending.swap(false, Ordering::AcqRel) {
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
    pub(super) fn new(signum: c_int, wake: &SignalWake) -> io::Result<Self> {
        Self::new_inner(signum, wake, None)
    }

    #[cfg(test)]
    fn new_with_probe(signum: c_int, wake: &SignalWake, probe: HandlerProbe) -> io::Result<Self> {
        Self::new_inner(signum, wake, Some(probe))
    }

    fn new_inner(
        signum: c_int,
        wake: &SignalWake,
        #[cfg(test)] probe: Option<HandlerProbe>,
        #[cfg(not(test))] _probe: Option<()>,
    ) -> io::Result<Self> {
        claim_signal(signum)?;

        let state = DeliveryState::new();
        #[cfg(test)]
        let state = DeliveryState { probe, ..state };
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
                wake.pending.store(true, Ordering::Release);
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
        self.state.take()
    }

    /// Removes this component's handler. The process claim intentionally
    /// persists, so reuse for this signum fails.
    pub(super) fn close(&mut self) -> bool {
        self.registration.take().is_none_or(unregister)
    }

    #[cfg(test)]
    pub(super) fn set_count_for_test(&self, count: usize) {
        self.state.count.store(count, Ordering::Relaxed);
    }

    #[cfg(test)]
    pub(super) fn count_for_test(&self) -> usize {
        self.state.count.load(Ordering::Acquire)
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

fn claim_signal(signum: c_int) -> io::Result<()> {
    if !matches!(
        signum,
        SIGHUP | SIGINT | SIGUSR1 | SIGUSR2 | SIGTERM | SIGCHLD | SIGCONT | SIGWINCH
    ) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "signal is not in the tmux role set",
        ));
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
#[path = "signal_tests.rs"]
mod tests;
