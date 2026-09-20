//! Isolated signal delivery counter used by the Tokio reactor.

use std::collections::VecDeque;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::task::{Context, Poll};

use core::ffi::c_int;

use signal_hook_registry::{SigId, register, unregister};
use tokio::signal::unix::{Signal, SignalKind, signal};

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
    listener: Signal,
    state: Option<Arc<DeliveryState>>,
    registration: Option<SigId>,
}

struct RoleSignalSource {
    signum: c_int,
    receiver: SignalReceiver,
}

/// The process role's unique installed signal receivers and undispatched facts.
pub(crate) struct RoleSignalReceivers {
    sources: Vec<RoleSignalSource>,
    outstanding: [usize; ROLE_SIGNALS.len()],
    queued: [bool; ROLE_SIGNALS.len()],
    ready: VecDeque<usize>,
}

impl RoleSignalReceivers {
    /// Installs each role receiver exactly once inside the active role runtime.
    pub(crate) fn install() -> io::Result<Self> {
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
                receiver: SignalReceiver::new(signum)?,
            });
        }

        Ok(Self {
            sources,
            outstanding: [0; ROLE_SIGNALS.len()],
            queued: [false; ROLE_SIGNALS.len()],
            ready,
        })
    }

    /// Collects completed handler deliveries without collapsing counted facts.
    pub(crate) fn poll_progress(&mut self, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        for index in 0..self.sources.len() {
            let source = &mut self.sources[index];
            let wake_ready = source.receiver.poll_ready(context).is_ready();
            let delivered = source.receiver.take_deliveries();
            if delivered.overflowed {
                return Poll::Ready(Err(delivery_count_overflow()));
            }
            let calls = if source.signum == SIGCHLD {
                usize::from(wake_ready)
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

impl SignalReceiver {
    /// Claims one role signal for the process, installs counting first, and then
    /// creates Tokio's process-lifetime wake source.
    ///
    /// Call inside an entered I/O-enabled runtime, before any other Tokio
    /// listener has registered this signum.
    ///
    /// A signal can be constructed only once per process, even after this owner
    /// is closed: Tokio does not restore its handler, so a later counter could
    /// no longer precede Tokio's first registration. A failed construction also
    /// consumes the claim because registry registration errors do not specify
    /// whether the action was installed.
    pub(super) fn new(signum: c_int) -> io::Result<Self> {
        Self::new_inner(signum, None)
    }

    #[cfg(test)]
    fn new_with_probe(signum: c_int, probe: HandlerProbe) -> io::Result<Self> {
        Self::new_inner(signum, Some(probe))
    }

    fn new_inner(
        signum: c_int,
        #[cfg(test)] probe: Option<HandlerProbe>,
        #[cfg(not(test))] _probe: Option<()>,
    ) -> io::Result<Self> {
        claim_signal(signum)?;

        let state = (signum != SIGCHLD).then(|| {
            let state = DeliveryState::new();
            #[cfg(test)]
            let state = DeliveryState { probe, ..state };
            Arc::new(state)
        });
        let registration = match state.as_ref() {
            Some(state) => {
                let handler_state = Arc::clone(state);
                // SAFETY: the handler only performs lock-free atomic operations;
                // it does not allocate, lock, use TLS, log, panic, clone, or drop.
                Some(unsafe { register(signum, move || handler_state.record()) }?)
            }
            None => None,
        };

        let listener = match signal(SignalKind::from_raw(signum)) {
            Ok(listener) => listener,
            Err(error) => {
                if let Some(registration) = registration {
                    let _removed = unregister(registration);
                }
                return Err(error);
            }
        };

        Ok(Self {
            listener,
            state,
            registration,
        })
    }

    pub(super) fn poll_ready(&mut self, context: &mut Context<'_>) -> Poll<()> {
        self.listener.poll_recv(context).map(|_| ())
    }

    pub(super) fn take_deliveries(&self) -> DeliveryCount {
        self.state
            .as_ref()
            .map_or_else(DeliveryCount::default, |state| state.take())
    }

    /// Removes only this component's counter. Tokio's process-wide handler and
    /// the process claim intentionally persist, so reuse for this signum fails.
    pub(super) fn close(&mut self) -> bool {
        self.registration.take().is_none_or(unregister)
    }

    #[cfg(test)]
    pub(super) fn set_count_for_test(&self, count: usize) {
        self.state
            .as_ref()
            .expect("SIGCHLD has no delivery counter")
            .count
            .store(count, Ordering::Relaxed);
    }

    #[cfg(test)]
    pub(super) fn count_for_test(&self) -> usize {
        self.state
            .as_ref()
            .map_or(0, |state| state.count.load(Ordering::Acquire))
    }

    #[cfg(test)]
    fn state_weak_for_test(&self) -> std::sync::Weak<DeliveryState> {
        Arc::downgrade(
            self.state
                .as_ref()
                .expect("SIGCHLD has no delivery counter"),
        )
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
