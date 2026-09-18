//! Isolated signal delivery counter used by the Tokio reactor.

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

#[cfg(test)]
#[derive(Clone)]
struct HandlerProbe {
    entered: Arc<AtomicBool>,
    release: Arc<AtomicBool>,
}

#[cfg(test)]
#[path = "signal_tests.rs"]
mod tests;
