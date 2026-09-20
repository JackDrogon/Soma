/*
 * Copyright (c) 2000-2007 Niels Provos <provos@citi.umich.edu>
 * Copyright (c) 2007-2012 Niels Provos and Nick Mathewson
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright notice, this list of
 *    conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright notice, this list of
 *    conditions and the following disclaimer in the documentation and/or other materials
 *    provided with the distribution.
 * 3. The name of the author may not be used to endorse or promote products derived from this
 *    software without specific prior written permission.
 *
 * THIS SOFTWARE IS PROVIDED BY THE AUTHOR ``AS IS'' AND ANY EXPRESS OR
 * IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES
 * OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED.
 * IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY DIRECT, INDIRECT,
 * INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT
 * NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
 * DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
 * THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF
 * THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */

//! Tokio event host used when the compile-time backend feature selects it.

#[cfg(test)]
use std::cell::Cell;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::future::{Future, poll_fn};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::task::{Context, Poll};
use std::time::Duration;

use core::ffi::{c_int, c_short, c_void};

use tokio::io::Interest;
use tokio::io::unix::AsyncFd;
#[cfg(test)]
use tokio::runtime::Runtime;
use tokio::time::{Instant, Sleep, sleep_until};

#[cfg(test)]
use crate::platform::libc_bindings::SIGCHLD;
use crate::platform::libc_bindings::{
    __errno_location, EBADF, EINTR, ENOMEM, EOVERFLOW, POLLIN, POLLNVAL, POLLOUT, iovec, poll,
    pollfd, readv, write,
};
#[cfg(test)]
use crate::runtime::build_current_thread;
use crate::runtime::{EventCallback, EventToken, event};

use super::fd::{FdClass, ImmediateKind, classify};
#[cfg(test)]
use super::signal::{ROLE_SIGNALS, SignalReceiver};
use super::slots::TokenSlots;

pub(super) const EV_TIMEOUT: c_short = 0x01;
pub(super) const EV_READ: c_short = 0x02;
pub(super) const EV_WRITE: c_short = 0x04;
pub(super) const EV_SIGNAL: c_short = 0x08;
pub(super) const EV_PERSIST: c_short = 0x10;

const IO_EVENTS: c_short = EV_READ | EV_WRITE;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum WaitMode {
    Block,
    NonBlock,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum LoopOutcome {
    Dispatched,
    Idle,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum IoDirection {
    Read,
    Write,
}

#[derive(Debug)]
pub(crate) enum IoAttempt<T> {
    NoReadiness,
    WouldBlock,
    Ready(T),
    Error(io::Error),
}

/// A borrowed descriptor identity. Dropping it never closes the descriptor.
///
/// The caller must keep the same nonblocking descriptor open from a successful
/// `arm` until `before_fd_change` returns, and must call that gateway before
/// close, dup-overwrite, or ownership transfer.
#[derive(Debug)]
pub(crate) struct RawFdRef(RawFd);

impl AsRawFd for RawFdRef {
    fn as_raw_fd(&self) -> RawFd {
        self.0
    }
}

impl Read for &RawFdRef {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let vector = iovec {
            iov_base: buffer.as_mut_ptr().cast(),
            iov_len: buffer.len(),
        };
        let result = unsafe { readv(self.0, &raw const vector, 1) };
        if result < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(result as usize)
        }
    }
}

impl Write for &RawFdRef {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let result = unsafe { write(self.0, buffer.as_ptr().cast(), buffer.len()) };
        if result < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(result as usize)
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct EventConfig {
    fd: c_int,
    events: c_short,
    callback: EventCallback,
    argument: *mut c_void,
}

struct TimerState {
    deadline: Instant,
    interval: Option<Duration>,
    sleep: Pin<Box<Sleep>>,
    pending: bool,
}

struct EventState {
    config: EventConfig,
    revision: u64,
    retained_registration: Option<u64>,
    io_pending: bool,
    signal_pending: bool,
    timer: Option<TimerState>,
    queued_mask: c_short,
    queued_calls: usize,
    inflight_mask: c_short,
    inflight_calls: usize,
    once: bool,
}

impl EventState {
    fn new(config: EventConfig, once: bool) -> Self {
        Self {
            config,
            revision: 1,
            retained_registration: None,
            io_pending: false,
            signal_pending: false,
            timer: None,
            queued_mask: 0,
            queued_calls: 0,
            inflight_mask: 0,
            inflight_calls: 0,
            once,
        }
    }

    fn persistent(&self) -> bool {
        self.config.events & EV_PERSIST != 0
    }

    fn pending_mask(&self) -> c_short {
        let mut mask = self.queued_mask;
        if self.io_pending {
            mask |= self.config.events & IO_EVENTS;
        }
        if self.signal_pending {
            mask |= EV_SIGNAL;
        }
        if self.timer.as_ref().is_some_and(|timer| timer.pending) {
            mask |= EV_TIMEOUT;
        }
        mask
    }
}

enum FdBinding {
    Pending {
        token: EventToken,
        revision: u64,
        interests: c_short,
    },
    Retained(EventToken),
    QueuedHold(EventToken),
    DispatchHold(EventToken),
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum IdleBindingSnapshot {
    MissingRegistration,
    MissingBinding,
    Pending { revision: u64, interests: c_short },
    Retained,
    QueuedHold,
    DispatchHold,
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum IdleSnapshot {
    MissingEvent {
        token: EventToken,
        captured_now: Option<Instant>,
        ready_contains: bool,
    },
    Event {
        token: EventToken,
        revision: u64,
        queued_mask: c_short,
        io_pending: bool,
        timer_pending: bool,
        timer_deadline: Option<Instant>,
        captured_now: Option<Instant>,
        timer_due: bool,
        ready_contains: bool,
        binding: IdleBindingSnapshot,
    },
}

impl FdBinding {
    fn token(&self) -> EventToken {
        match *self {
            Self::Pending { token, .. }
            | Self::Retained(token)
            | Self::QueuedHold(token)
            | Self::DispatchHold(token) => token,
        }
    }
}

enum FdSource {
    Pollable(AsyncFd<RawFdRef>),
    Immediate { fd: RawFdRef, kind: ImmediateKind },
}

struct FdRegistration {
    id: u64,
    source: FdSource,
    bindings: Vec<FdBinding>,
}

struct PreparedFdBinding {
    fd: RawFd,
    token: EventToken,
    revision: u64,
    interests: c_short,
    registration: Option<FdRegistration>,
}

#[derive(Debug)]
pub(super) struct RegistrationLease {
    core: Weak<RefCell<HostCore>>,
    fd: RawFd,
    registration_id: u64,
    owners: [EventToken; 2],
}

struct PreparedPersistentTimerRearm {
    revision: u64,
    deadline: Instant,
    binding: Option<PreparedFdBinding>,
}

#[cfg(test)]
struct RoleSignalSource {
    signum: c_int,
    receiver: SignalReceiver,
}

impl FdRegistration {
    fn new(id: u64, source: FdSource, bindings: Vec<FdBinding>) -> Self {
        Self {
            id,
            source,
            bindings,
        }
    }

    fn watches(&self, interest: c_short) -> bool {
        self.bindings.iter().any(|binding| {
            matches!(binding, FdBinding::Pending { interests, .. } if interests & interest != 0)
        })
    }

    fn rearm_binding(&mut self, token: EventToken, revision: u64, interests: c_short) -> bool {
        let Some(index) = self
            .bindings
            .iter()
            .position(|binding| binding.token() == token)
        else {
            return false;
        };
        let pending = FdBinding::Pending {
            token,
            revision,
            interests,
        };
        if matches!(self.bindings[index], FdBinding::Pending { .. }) {
            self.bindings[index] = pending;
        } else {
            self.bindings[..=index].rotate_right(1);
            self.bindings[0] = pending;
        }
        true
    }

    fn authorizes(&self, token: EventToken, direction: c_short) -> bool {
        self.bindings.iter().any(|binding| match *binding {
            FdBinding::Pending {
                token: bound,
                interests,
                ..
            } => bound == token && interests & direction != 0,
            FdBinding::QueuedHold(bound) | FdBinding::DispatchHold(bound) => bound == token,
            FdBinding::Retained(_) => false,
        })
    }
}

impl Drop for RegistrationLease {
    fn drop(&mut self) {
        let Some(core) = self.core.upgrade() else {
            return;
        };
        core.borrow_mut()
            .release_retained_registration(self.fd, self.registration_id, self.owners);
    }
}

#[derive(Default)]
struct HostCore {
    events: TokenSlots<EventState>,
    registrations: HashMap<RawFd, FdRegistration>,
    last_registration_id: u64,
    ready: VecDeque<EventToken>,
    activations: Vec<(EventToken, u64, c_short, usize)>,
    timers: Vec<(Instant, EventToken, u64)>,
    #[cfg(test)]
    role_signals: Option<Vec<RoleSignalSource>>,
    in_loop: bool,
    turn_now: Option<Instant>,
    #[cfg(test)]
    fail_next_capacity: Cell<bool>,
    #[cfg(test)]
    before_yield: Option<Box<dyn FnOnce()>>,
    #[cfg(test)]
    idle_snapshot_token: Option<EventToken>,
    #[cfg(test)]
    last_idle_snapshot: Option<IdleSnapshot>,
}

impl HostCore {
    fn event(&self, token: EventToken) -> io::Result<&EventState> {
        self.events
            .get(token)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "stale event token"))
    }

    fn event_mut(&mut self, token: EventToken) -> io::Result<&mut EventState> {
        self.events
            .get_mut(token)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "stale event token"))
    }

    fn fail_capacity_if_requested(&self) -> io::Result<()> {
        #[cfg(test)]
        if self.fail_next_capacity.replace(false) {
            return Err(out_of_memory());
        }
        Ok(())
    }

    fn reserve_event_capacity(&mut self) -> io::Result<()> {
        let live_after_insert = self.events.len() + 1;
        self.ready
            .try_reserve(live_after_insert.saturating_sub(self.ready.len()))
            .map_err(|_| out_of_memory())?;
        self.activations
            .try_reserve(live_after_insert.saturating_sub(self.activations.len()))
            .map_err(|_| out_of_memory())?;
        self.timers
            .try_reserve(live_after_insert.saturating_sub(self.timers.len()))
            .map_err(|_| out_of_memory())
    }

    fn commit_fd_binding(&mut self, prepared: PreparedFdBinding) {
        let PreparedFdBinding {
            fd,
            token,
            revision,
            interests,
            registration,
        } = prepared;
        if let Some(registration) = registration {
            self.last_registration_id = registration.id;
            self.registrations.insert(fd, registration);
            return;
        }

        let registration = self
            .registrations
            .get_mut(&fd)
            .expect("prepared registration disappeared");
        if !registration.rearm_binding(token, revision, interests) {
            registration.bindings.insert(
                0,
                FdBinding::Pending {
                    token,
                    revision,
                    interests,
                },
            );
        }
    }

    fn queue_activation(
        &mut self,
        token: EventToken,
        mask: c_short,
        calls: c_short,
    ) -> io::Result<()> {
        if mask == 0 {
            return Ok(());
        }
        let already_queued = self.event(token)?.queued_mask != 0;
        if !already_queued && self.ready.len() == self.ready.capacity() {
            return Err(out_of_memory());
        }

        let event = self.event_mut(token)?;
        if already_queued {
            event.queued_mask |= mask;
            return Ok(());
        }
        event.queued_mask = mask;
        event.queued_calls = if event.config.events & EV_SIGNAL != 0 {
            calls.max(0) as usize
        } else {
            1
        };
        self.ready.push_back(token);
        Ok(())
    }

    fn queue_counted_delivery(
        &mut self,
        token: EventToken,
        revision: u64,
        calls: usize,
    ) -> io::Result<()> {
        if calls == 0 {
            return Ok(());
        }
        let event = self.event(token)?;
        if event.revision != revision || !event.signal_pending {
            return Ok(());
        }

        let already_queued = event.queued_mask != 0;
        let merged_calls = if already_queued {
            event
                .queued_calls
                .checked_add(calls)
                .ok_or_else(delivery_count_overflow)?
        } else {
            calls
        };
        if !already_queued && self.ready.len() == self.ready.capacity() {
            return Err(out_of_memory());
        }

        let event = self.event_mut(token)?;
        event.queued_mask |= EV_SIGNAL;
        event.queued_calls = merged_calls;
        if !already_queued {
            self.ready.push_back(token);
        }
        Ok(())
    }

    fn cancel_queued(&mut self, token: EventToken) {
        if let Some(event) = self.events.get_mut(token) {
            event.queued_mask = 0;
            event.queued_calls = 0;
        }
        self.ready.retain(|queued| *queued != token);
    }

    fn expire_timer(&mut self, token: EventToken, revision: u64) -> io::Result<()> {
        let Some(event) = self.events.get_mut(token) else {
            return Ok(());
        };
        if event.revision != revision || !event.timer.as_ref().is_some_and(|timer| timer.pending) {
            return Ok(());
        }
        let fd = event.config.fd;
        let had_io = event.io_pending;
        event.io_pending = false;
        event.signal_pending = false;
        event
            .timer
            .as_mut()
            .expect("pending timer disappeared")
            .pending = false;
        event.inflight_mask = 0;
        event.inflight_calls = 0;
        self.cancel_queued(token);
        if had_io {
            self.hold_queued_io(fd, token);
        }
        self.queue_activation(token, EV_TIMEOUT, 1)
    }

    fn release_io_binding(&mut self, fd: RawFd, token: EventToken, retain: bool) {
        let Some(registration) = self.registrations.get_mut(&fd) else {
            return;
        };
        let Some(index) = registration
            .bindings
            .iter()
            .position(|binding| binding.token() == token)
        else {
            return;
        };
        if retain {
            registration.bindings[index] = FdBinding::Retained(token);
        } else {
            registration.bindings.remove(index);
        }
        if registration.bindings.is_empty() {
            self.registrations.remove(&fd);
        }
    }

    fn hold_queued_io(&mut self, fd: RawFd, token: EventToken) {
        let Some(registration) = self.registrations.get_mut(&fd) else {
            return;
        };
        if let Some(binding) = registration.bindings.iter_mut().find(|binding| {
            matches!(binding, FdBinding::Pending { token: pending, .. } if *pending == token)
        }) {
            *binding = FdBinding::QueuedHold(token);
        }
    }

    fn hold_dispatch_io(&mut self, fd: RawFd, token: EventToken) -> bool {
        let Some(registration) = self.registrations.get_mut(&fd) else {
            return false;
        };
        let Some(binding) = registration
            .bindings
            .iter_mut()
            .find(|binding| binding.token() == token)
        else {
            return false;
        };
        *binding = FdBinding::DispatchHold(token);
        true
    }

    fn release_dispatch_hold(&mut self, fd: RawFd, token: EventToken) {
        let retained_registration = self
            .events
            .get(token)
            .and_then(|event| event.retained_registration);
        let Some(registration) = self.registrations.get_mut(&fd) else {
            return;
        };
        let Some(index) = registration
            .bindings
            .iter()
            .position(|binding| matches!(binding, FdBinding::DispatchHold(held) if *held == token))
        else {
            return;
        };
        if retained_registration == Some(registration.id) {
            registration.bindings[index] = FdBinding::Retained(token);
        } else {
            registration.bindings.remove(index);
        }
        if registration.bindings.is_empty() {
            self.registrations.remove(&fd);
        }
    }

    fn disarm(&mut self, token: EventToken) -> io::Result<()> {
        self.event(token)?;
        self.disarm_sources(token);
        Ok(())
    }

    fn disarm_sources(&mut self, token: EventToken) {
        let Some(event) = self.events.get_mut(token) else {
            return;
        };
        let fd = event.config.fd;
        let has_io_config = event.config.events & IO_EVENTS != 0;
        let retained_registration = event.retained_registration;
        event.io_pending = false;
        event.signal_pending = false;
        if let Some(timer) = event.timer.as_mut() {
            timer.pending = false;
        }
        event.inflight_mask = 0;
        event.inflight_calls = 0;
        self.cancel_queued(token);
        if has_io_config {
            let retain = retained_registration.is_some_and(|id| {
                self.registrations
                    .get(&fd)
                    .is_some_and(|registration| registration.id == id)
            });
            self.release_io_binding(fd, token, retain);
        }
    }

    fn force_release(&mut self, token: EventToken) {
        if self.events.get(token).is_none() {
            return;
        }
        self.disarm_sources(token);
        drop(self.events.take(token));
    }

    fn has_poll_sources(&self) -> bool {
        #[cfg(test)]
        let has_role_signals = self.role_signals.is_some()
            && self.events.tokens().any(|token| {
                self.events
                    .get(token)
                    .is_some_and(|event| event.signal_pending)
            });
        #[cfg(not(test))]
        let has_role_signals = false;

        self.registrations
            .values()
            .any(|registration| registration.watches(IO_EVENTS))
            || has_role_signals
            || self.events.tokens().any(|token| {
                self.events
                    .get(token)
                    .is_some_and(|event| event.timer.as_ref().is_some_and(|timer| timer.pending))
            })
    }

    #[cfg(test)]
    fn signal_configuration_error(&self) -> Option<io::Error> {
        let mut pending_signals = self.events.tokens().filter_map(|token| {
            self.events
                .get(token)
                .and_then(|event| event.signal_pending.then_some(event.config.fd))
        });
        let first = pending_signals.next()?;
        let Some(sources) = self.role_signals.as_ref() else {
            return Some(io::Error::new(
                io::ErrorKind::NotConnected,
                "role signal receivers are not installed",
            ));
        };
        if std::iter::once(first)
            .chain(pending_signals)
            .all(|signum| sources.iter().any(|source| source.signum == signum))
        {
            None
        } else {
            Some(io::Error::new(
                io::ErrorKind::InvalidInput,
                "signal event is outside the installed tmux role set",
            ))
        }
    }

    fn shutdown(&mut self) {
        self.registrations.clear();
        self.ready.clear();
        self.activations.clear();
        self.timers.clear();
        while self.events.take_next().is_some() {}
        #[cfg(test)]
        drop(self.role_signals.take());
    }

    fn release_retained_registration(
        &mut self,
        fd: RawFd,
        registration_id: u64,
        owners: [EventToken; 2],
    ) {
        for token in owners {
            if self
                .events
                .get(token)
                .is_some_and(|event| event.retained_registration == Some(registration_id))
            {
                self.events
                    .get_mut(token)
                    .expect("checked retained event disappeared")
                    .retained_registration = None;
            }
        }

        let Some(registration) = self.registrations.get_mut(&fd) else {
            return;
        };
        if registration.id != registration_id {
            return;
        }
        registration.bindings.retain(
            |binding| !matches!(binding, FdBinding::Retained(token) if owners.contains(token)),
        );
        if registration.bindings.is_empty() {
            self.registrations.remove(&fd);
        }
    }

    fn stop_io_interest(&mut self, fd: RawFd, token: EventToken) {
        let Some(retained_registration) = self
            .events
            .get(token)
            .map(|event| event.retained_registration)
        else {
            return;
        };
        let retain = retained_registration.is_some_and(|id| {
            self.registrations
                .get(&fd)
                .is_some_and(|registration| registration.id == id)
        });
        self.events
            .get_mut(token)
            .expect("checked I/O event disappeared")
            .io_pending = false;
        self.cancel_queued(token);
        self.release_io_binding(fd, token, retain);
    }

    #[cfg(test)]
    fn capture_idle_snapshot(&mut self) {
        let Some(token) = self.idle_snapshot_token else {
            return;
        };
        let captured_now = self.turn_now;
        let ready_contains = self.ready.contains(&token);
        let Some(event) = self.events.get(token) else {
            self.last_idle_snapshot = Some(IdleSnapshot::MissingEvent {
                token,
                captured_now,
                ready_contains,
            });
            return;
        };
        let timer_pending = event.timer.as_ref().is_some_and(|timer| timer.pending);
        let timer_deadline = event.timer.as_ref().map(|timer| timer.deadline);
        let timer_due = timer_pending
            && captured_now
                .zip(timer_deadline)
                .is_some_and(|(now, deadline)| deadline <= now);
        let binding = match self.registrations.get(&event.config.fd) {
            None => IdleBindingSnapshot::MissingRegistration,
            Some(registration) => match registration
                .bindings
                .iter()
                .find(|binding| binding.token() == token)
            {
                None => IdleBindingSnapshot::MissingBinding,
                Some(FdBinding::Pending {
                    revision,
                    interests,
                    ..
                }) => IdleBindingSnapshot::Pending {
                    revision: *revision,
                    interests: *interests,
                },
                Some(FdBinding::Retained(_)) => IdleBindingSnapshot::Retained,
                Some(FdBinding::QueuedHold(_)) => IdleBindingSnapshot::QueuedHold,
                Some(FdBinding::DispatchHold(_)) => IdleBindingSnapshot::DispatchHold,
            },
        };
        self.last_idle_snapshot = Some(IdleSnapshot::Event {
            token,
            revision: event.revision,
            queued_mask: event.queued_mask,
            io_pending: event.io_pending,
            timer_pending,
            timer_deadline,
            captured_now,
            timer_due,
            ready_contains,
            binding,
        });
    }
}

/// Isolated collection and synchronous-dispatch host for legacy resources.
pub(super) struct EventHost {
    core: Rc<RefCell<HostCore>>,
    // Unit tests may drive an isolated host directly. Production always uses
    // the role runtime and never reaches this convenience driver.
    #[cfg(test)]
    runtime: Option<Runtime>,
    #[cfg(test)]
    fd_source_creations: Cell<usize>,
    #[cfg(test)]
    next_readiness_error: Cell<Option<c_int>>,
}

impl EventHost {
    #[cfg(not(test))]
    pub(super) fn new_for_role() -> io::Result<Self> {
        let core = Rc::try_new(RefCell::new(HostCore::default())).map_err(|_| out_of_memory())?;
        Ok(Self { core })
    }

    #[cfg(test)]
    pub(super) fn new_for_role() -> io::Result<Self> {
        let core = Rc::try_new(RefCell::new(HostCore::default())).map_err(|_| out_of_memory())?;
        Ok(Self {
            core,
            runtime: None,
            fd_source_creations: Cell::new(0),
            next_readiness_error: Cell::new(None),
        })
    }

    #[cfg(test)]
    pub(super) fn new() -> io::Result<Self> {
        let mut host = Self::new_for_role()?;
        host.runtime = Some(build_current_thread()?);
        Ok(host)
    }

    #[cfg(test)]
    fn new_paused_for_test() -> io::Result<Self> {
        use tokio::runtime::Builder;

        let runtime = Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .start_paused(true)
            .build()?;
        let core = Rc::try_new(RefCell::new(HostCore::default())).map_err(|_| out_of_memory())?;
        Ok(Self {
            core,
            runtime: Some(runtime),
            fd_source_creations: Cell::new(0),
            next_readiness_error: Cell::new(None),
        })
    }

    /// Installs the fixed tmux role signal sources in this host's runtime.
    ///
    /// Production must call this exactly once after the final daemon fork and
    /// before blocking on signal events. Dropping the host unregisters this
    /// component's delivery counters; it does not restore OS signal dispositions.
    #[cfg(test)]
    pub(super) fn install_role_signals_for_test(&self) -> io::Result<()> {
        {
            let core = self.core.borrow();
            if core.role_signals.is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "role signal receivers are already installed",
                ));
            }
            if core.in_loop {
                return Err(io::Error::other(
                    "role signal receivers cannot be installed inside the event loop",
                ));
            }
        }

        let mut sources = Vec::new();
        sources
            .try_reserve_exact(ROLE_SIGNALS.len())
            .map_err(|_| out_of_memory())?;
        self.with_runtime_context(|| {
            for signum in ROLE_SIGNALS {
                sources.push(RoleSignalSource {
                    signum,
                    receiver: SignalReceiver::new(signum)?,
                });
            }
            Ok::<(), io::Error>(())
        })?;
        self.core.borrow_mut().role_signals = Some(sources);
        Ok(())
    }

    fn with_runtime_context<R>(&self, operation: impl FnOnce() -> R) -> R {
        #[cfg(test)]
        let _entered = self.runtime.as_ref().map(Runtime::enter);
        operation()
    }

    /// Assigns callback and source metadata to an event owner.
    ///
    /// # Safety
    /// `callback` must satisfy the C ABI and `argument` must be valid for every
    /// invocation caused by subsequent arms or activations, including after a
    /// disarm. Disarm retains this configuration; reinitialization, release, or
    /// host shutdown ends its callback obligation. For each I/O arm, `fd` must
    /// remain the same open nonblocking descriptor until disarm, reinitialization,
    /// release, or `before_fd_change` completes.
    pub(super) unsafe fn initialize(
        &self,
        owner: &mut event,
        fd: c_int,
        events: c_short,
        callback: EventCallback,
        argument: *mut c_void,
    ) -> io::Result<()> {
        let config = EventConfig {
            fd,
            events,
            callback,
            argument,
        };
        let mut core = self.core.borrow_mut();
        if core.events.get(owner.token).is_some() {
            core.disarm(owner.token)?;
            let event = core.event_mut(owner.token)?;
            event.config = config;
            event.timer = None;
            return Ok(());
        }

        if core.events.will_add_slot() {
            core.fail_capacity_if_requested()?;
        }
        core.reserve_event_capacity()?;
        let token = core
            .events
            .reserve_with(EventState::new(config, false), || Ok(()))
            .map_err(|()| out_of_memory())?;
        owner.token = token;
        Ok(())
    }

    pub(super) fn arm(&self, owner: &event, timeout: Option<Duration>) -> io::Result<()> {
        self.arm_token(owner.token, timeout)
    }

    pub(super) fn retain_registration(
        &self,
        fd: RawFd,
        owners: [EventToken; 2],
    ) -> io::Result<RegistrationLease> {
        if owners[0] == owners[1] {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "retained read and write owners must be distinct",
            ));
        }

        {
            let core = self.core.borrow();
            for (token, direction) in owners.into_iter().zip([EV_READ, EV_WRITE]) {
                let event = core.event(token)?;
                if event.config.fd != fd || event.config.events & direction == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "retained owner does not match the FD and I/O direction",
                    ));
                }
                if event.retained_registration.is_some() {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        "event owner already has a retained registration",
                    ));
                }
                if core.registrations.get(&fd).is_some_and(|registration| {
                    registration
                        .bindings
                        .iter()
                        .any(|binding| binding.token() == token)
                }) {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        "event owner already has an FD binding",
                    ));
                }
            }
        }

        let needs_registration = !self.core.borrow().registrations.contains_key(&fd);
        let prepared = if needs_registration {
            self.core.borrow().fail_capacity_if_requested()?;
            let mut bindings = Vec::new();
            bindings.try_reserve_exact(2).map_err(|_| out_of_memory())?;
            bindings.extend(owners.into_iter().map(FdBinding::Retained));
            self.core
                .borrow_mut()
                .registrations
                .try_reserve(1)
                .map_err(|_| out_of_memory())?;
            let id = self
                .core
                .borrow()
                .last_registration_id
                .checked_add(1)
                .ok_or_else(registration_id_exhausted)?;
            Some(FdRegistration::new(
                id,
                self.create_fd_source(fd)?,
                bindings,
            ))
        } else {
            self.core.borrow().fail_capacity_if_requested()?;
            self.core
                .borrow_mut()
                .registrations
                .get_mut(&fd)
                .expect("checked registration disappeared")
                .bindings
                .try_reserve_exact(2)
                .map_err(|_| out_of_memory())?;
            None
        };

        let registration_id = {
            let mut core = self.core.borrow_mut();
            if let Some(registration) = prepared {
                let id = registration.id;
                core.last_registration_id = id;
                core.registrations.insert(fd, registration);
                id
            } else {
                let registration = core
                    .registrations
                    .get_mut(&fd)
                    .expect("retained registration disappeared");
                registration
                    .bindings
                    .extend(owners.into_iter().map(FdBinding::Retained));
                registration.id
            }
        };

        let mut core = self.core.borrow_mut();
        for token in owners {
            core.event_mut(token)?.retained_registration = Some(registration_id);
        }
        drop(core);
        Ok(RegistrationLease {
            core: Rc::downgrade(&self.core),
            fd,
            registration_id,
            owners,
        })
    }

    fn prepare_fd_binding(
        &self,
        fd: RawFd,
        token: EventToken,
        revision: u64,
        interests: c_short,
    ) -> io::Result<PreparedFdBinding> {
        let (needs_registration, needs_binding) = {
            let core = self.core.borrow();
            match core.registrations.get(&fd) {
                None => (true, false),
                Some(registration) => (
                    false,
                    !registration
                        .bindings
                        .iter()
                        .any(|binding| binding.token() == token),
                ),
            }
        };
        let registration = if needs_registration {
            self.core.borrow().fail_capacity_if_requested()?;
            let mut bindings = Vec::new();
            bindings.try_reserve(1).map_err(|_| out_of_memory())?;
            bindings.push(FdBinding::Pending {
                token,
                revision,
                interests,
            });
            self.core
                .borrow_mut()
                .registrations
                .try_reserve(1)
                .map_err(|_| out_of_memory())?;
            let id = self
                .core
                .borrow()
                .last_registration_id
                .checked_add(1)
                .ok_or_else(registration_id_exhausted)?;
            Some(FdRegistration::new(
                id,
                self.create_fd_source(fd)?,
                bindings,
            ))
        } else {
            if needs_binding {
                self.core.borrow().fail_capacity_if_requested()?;
                self.core
                    .borrow_mut()
                    .registrations
                    .get_mut(&fd)
                    .expect("checked registration disappeared")
                    .bindings
                    .try_reserve(1)
                    .map_err(|_| out_of_memory())?;
            }
            None
        };

        Ok(PreparedFdBinding {
            fd,
            token,
            revision,
            interests,
            registration,
        })
    }

    fn create_fd_source(&self, fd: RawFd) -> io::Result<FdSource> {
        let class = match classify(fd) {
            Ok(class) => class,
            Err(error) => {
                #[cfg(feature = "usdt-probes")]
                crate::runtime::trace::probes::fd__register!(|| (
                    fd,
                    crate::runtime::trace::FD_UNKNOWN,
                    error.raw_os_error().unwrap_or(0),
                ));
                return Err(error);
            }
        };
        let source = match class {
            FdClass::Pollable => {
                self.with_runtime_context(|| AsyncFd::new(RawFdRef(fd)).map(FdSource::Pollable))
            }
            FdClass::Immediate(kind) => Ok(FdSource::Immediate {
                fd: RawFdRef(fd),
                kind,
            }),
        };
        #[cfg(feature = "usdt-probes")]
        crate::runtime::trace::probes::fd__register!(|| (
            fd,
            match class {
                FdClass::Pollable => crate::runtime::trace::FD_POLLABLE,
                FdClass::Immediate(ImmediateKind::RegularFile) => {
                    crate::runtime::trace::FD_REGULAR_FILE
                }
                FdClass::Immediate(ImmediateKind::Null) => crate::runtime::trace::FD_NULL,
                FdClass::Immediate(ImmediateKind::Full) => crate::runtime::trace::FD_FULL,
                FdClass::Immediate(ImmediateKind::Zero) => crate::runtime::trace::FD_ZERO,
            },
            source
                .as_ref()
                .err()
                .and_then(io::Error::raw_os_error)
                .unwrap_or(0),
        ));
        let source = source?;
        #[cfg(test)]
        self.fd_source_creations
            .set(self.fd_source_creations.get() + 1);
        Ok(source)
    }

    #[cfg(test)]
    pub(super) fn fd_source_creations_for_test(&self) -> usize {
        self.fd_source_creations.get()
    }

    #[cfg(test)]
    pub(super) fn registration_scan_order_for_test(&self) -> Vec<RawFd> {
        self.core.borrow().registrations.keys().copied().collect()
    }

    fn arm_token(&self, token: EventToken, timeout: Option<Duration>) -> io::Result<()> {
        let (
            next_revision,
            fd,
            interests,
            io_pending,
            queued,
            signal_pending,
            cached_now,
            persistent,
        ) = {
            let core = self.core.borrow();
            let event = core.event(token)?;
            (
                event
                    .revision
                    .checked_add(1)
                    .ok_or_else(revision_exhausted)?,
                event.config.fd,
                event.config.events & IO_EVENTS,
                event.io_pending,
                event.queued_mask != 0,
                event.signal_pending,
                core.turn_now,
                event.persistent(),
            )
        };
        let io_configured = fd >= 0 && interests != 0;
        let needs_registration = io_pending || (io_configured && !queued);
        let needs_signal = signal_pending
            || (!queued && self.core.borrow().event(token)?.config.events & EV_SIGNAL != 0);

        let base_now = cached_now.unwrap_or_else(|| self.with_runtime_context(Instant::now));

        if timeout.is_some() {
            self.core.borrow().fail_capacity_if_requested()?;
        }
        let prepared_timer = self.with_runtime_context(|| {
            timeout
                .map(|delay| make_timer(base_now, delay, persistent))
                .transpose()
        })?;

        let prepared_binding = needs_registration
            .then(|| self.prepare_fd_binding(fd, token, next_revision, interests))
            .transpose()?;

        let mut core = self.core.borrow_mut();
        if let Some(binding) = prepared_binding {
            core.commit_fd_binding(binding);
        }

        let event = core.event_mut(token)?;
        event.revision = next_revision;
        event.io_pending = needs_registration;
        event.signal_pending = needs_signal;
        if let Some(timer) = prepared_timer {
            event.timer = Some(timer);
        }
        let cancel_timeout_activation = timeout.is_some() && event.queued_mask & EV_TIMEOUT != 0;
        if cancel_timeout_activation {
            core.cancel_queued(token);
        }
        Ok(())
    }

    /// Replaces an old activation only after fallible timer/binding preparation
    /// succeeds. A failed replacement must leave the existing wait intact.
    pub(super) fn arm_at_io_batch_tail(&self, owner: &event) -> io::Result<()> {
        self.arm_token(owner.token, Some(Duration::ZERO))?;
        self.core.borrow_mut().cancel_queued(owner.token);
        Ok(())
    }

    pub(super) fn activate(
        &self,
        owner: &event,
        result: c_short,
        calls: c_short,
    ) -> io::Result<()> {
        self.core
            .borrow_mut()
            .queue_activation(owner.token, result, calls)
    }

    pub(super) fn initialized(&self, owner: &event) -> bool {
        self.core.borrow().events.get(owner.token).is_some()
    }

    pub(super) fn pending(&self, owner: &event, mask: c_short) -> c_short {
        self.core
            .borrow()
            .events
            .get(owner.token)
            .map_or(0, |event| event.pending_mask() & mask)
    }

    pub(super) fn disarm(&self, owner: &event) -> io::Result<()> {
        self.core.borrow_mut().disarm(owner.token)
    }

    pub(super) fn release(&self, owner: &mut event) {
        let token = std::mem::replace(&mut owner.token, EventToken::INVALID);
        self.core.borrow_mut().force_release(token);
    }

    /// Creates an ownerless one-shot callback.
    ///
    /// # Safety
    /// `callback` must satisfy the C ABI and `argument` must remain valid until
    /// the callback runs or the host is shut down. For an I/O event, `fd` must
    /// remain the same open nonblocking descriptor until dispatch completes;
    /// the caller must invoke `before_fd_change` before changing that identity.
    pub(super) unsafe fn schedule_once(
        &self,
        fd: c_int,
        events: c_short,
        callback: EventCallback,
        argument: *mut c_void,
        timeout: Option<Duration>,
    ) -> io::Result<()> {
        if events & (EV_SIGNAL | EV_PERSIST) != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "one-shot events cannot be persistent or signals",
            ));
        }
        if events & (EV_TIMEOUT | IO_EVENTS) == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "one-shot event has no supported source",
            ));
        }
        let config = EventConfig {
            fd,
            events,
            callback,
            argument,
        };
        let token = {
            let mut core = self.core.borrow_mut();
            if core.events.will_add_slot() {
                core.fail_capacity_if_requested()?;
            }
            core.reserve_event_capacity()?;
            core.events
                .reserve_with(EventState::new(config, true), || Ok(()))
                .map_err(|()| out_of_memory())?
        };

        let immediate_timeout = events & (EV_TIMEOUT | EV_SIGNAL | IO_EVENTS) == EV_TIMEOUT
            && timeout.is_none_or(|delay| delay.is_zero());
        let result = if immediate_timeout {
            self.core
                .borrow_mut()
                .queue_activation(token, EV_TIMEOUT, 1)
        } else {
            self.arm_token(token, timeout)
        };
        if result.is_err() {
            self.core.borrow_mut().force_release(token);
        }
        result
    }

    pub(super) fn before_fd_change(&self, fd: RawFd) -> io::Result<()> {
        let mut core = self.core.borrow_mut();
        core.registrations.remove(&fd);
        for event in core.events.values_mut() {
            if event.config.fd != fd || event.config.events & IO_EVENTS == 0 {
                continue;
            }
            event.io_pending = false;
            event.signal_pending = false;
            if let Some(timer) = event.timer.as_mut() {
                timer.pending = false;
            }
            event.retained_registration = None;
            event.queued_mask = 0;
            event.queued_calls = 0;
            event.inflight_mask = 0;
            event.inflight_calls = 0;
        }
        let HostCore { events, ready, .. } = &mut *core;
        ready.retain(|token| {
            events
                .get(*token)
                .is_some_and(|event| event.queued_mask != 0)
        });
        Ok(())
    }

    pub(super) fn shutdown(&self) {
        self.core.borrow_mut().shutdown();
    }

    pub(super) fn has_pending_sources(&self) -> bool {
        let core = self.core.borrow();
        !core.ready.is_empty() || core.has_poll_sources()
    }

    /// Runs one real syscall against the owner's registered descriptor and direction.
    ///
    /// The operation must use the supplied `RawFdRef` for exactly one syscall in
    /// `direction`. It must not fabricate `WouldBlock`: Tokio clears only that
    /// direction's cached readiness when the actual syscall returns it. Because
    /// the host core is borrowed during the operation, the closure must not run a
    /// parser, drain an application buffer, transfer or replace an FD, mutate the
    /// host, rearm an event, or invoke a business callback. Caller continuation
    /// runs only after the core borrow has ended.
    ///
    /// The outer error is reserved for owner/registration contract failures.
    /// Actual syscall results, including EOF, partial progress, and fatal errors,
    /// are represented by `IoAttempt`.
    pub(super) fn try_io<R>(
        &self,
        owner: &event,
        direction: IoDirection,
        operation: impl FnOnce(&RawFdRef) -> io::Result<R>,
    ) -> io::Result<IoAttempt<R>> {
        enum SourceAttempt<T> {
            Pollable(io::Result<T>, bool),
            Immediate(io::Result<T>),
        }

        let (fd, result) = {
            let core = self.core.borrow();
            let event = core.event(owner.token)?;
            let (configured_event, interest) = match direction {
                IoDirection::Read => (EV_READ, Interest::READABLE),
                IoDirection::Write => (EV_WRITE, Interest::WRITABLE),
            };
            if event.config.events & configured_event == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "I/O direction is not configured for event owner",
                ));
            }

            let registration = core.registrations.get(&event.config.fd).ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotConnected, "event FD is not registered")
            })?;
            if !registration.authorizes(owner.token, configured_event) {
                return Err(io::Error::new(
                    io::ErrorKind::NotConnected,
                    "event FD binding is not armed",
                ));
            }
            let result = match &registration.source {
                FdSource::Pollable(io) => {
                    let mut operation_called = false;
                    let result = io.try_io(interest, |fd| {
                        operation_called = true;
                        operation(fd)
                    });
                    SourceAttempt::Pollable(result, operation_called)
                }
                FdSource::Immediate { fd, kind: _ } => SourceAttempt::Immediate(operation(fd)),
            };
            (event.config.fd, result)
        };

        Ok(match result {
            SourceAttempt::Pollable(Ok(value), _) | SourceAttempt::Immediate(Ok(value)) => {
                IoAttempt::Ready(value)
            }
            SourceAttempt::Pollable(Err(error), true)
                if error.kind() == io::ErrorKind::WouldBlock =>
            {
                IoAttempt::WouldBlock
            }
            SourceAttempt::Pollable(Err(error), false)
                if error.kind() == io::ErrorKind::WouldBlock =>
            {
                IoAttempt::NoReadiness
            }
            SourceAttempt::Immediate(Err(error)) if error.kind() == io::ErrorKind::WouldBlock => {
                self.core.borrow_mut().stop_io_interest(fd, owner.token);
                IoAttempt::Error(error)
            }
            SourceAttempt::Pollable(Err(error), _) | SourceAttempt::Immediate(Err(error)) => {
                IoAttempt::Error(error)
            }
        })
    }

    /// Confirms current kernel readiness without consuming application data.
    ///
    /// Unlike `try_io`, this method is only a readiness probe. It always performs
    /// `poll(2)` with a zero timeout and clears only the requested direction's
    /// stale Tokio cache when the descriptor is not currently ready.
    pub(super) fn confirm_io_ready(
        &self,
        owner: &event,
        direction: IoDirection,
    ) -> io::Result<IoAttempt<()>> {
        let core = self.core.borrow();
        let event = core.event(owner.token)?;
        let configured_event = match direction {
            IoDirection::Read => EV_READ,
            IoDirection::Write => EV_WRITE,
        };
        if event.config.events & configured_event == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "I/O direction is not configured for event owner",
            ));
        }
        let registration = core.registrations.get(&event.config.fd).ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotConnected, "event FD is not registered")
        })?;
        if !registration.authorizes(owner.token, configured_event) {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "event FD binding is not armed",
            ));
        }

        let fd = match &registration.source {
            FdSource::Pollable(io) => io.get_ref().as_raw_fd(),
            FdSource::Immediate { fd, kind: _ } => fd.as_raw_fd(),
        };
        #[cfg(test)]
        let result = match self.next_readiness_error.take() {
            Some(errno) => Err(io::Error::from_raw_os_error(errno)),
            None => poll_io_ready(fd, direction),
        };
        #[cfg(not(test))]
        let result = poll_io_ready(fd, direction);
        if result
            .as_ref()
            .is_err_and(|error| error.kind() == io::ErrorKind::WouldBlock)
            && let FdSource::Pollable(source) = &registration.source
        {
            let interest = match direction {
                IoDirection::Read => Interest::READABLE,
                IoDirection::Write => Interest::WRITABLE,
            };
            let _ = source.try_io(interest, |_| Err::<(), _>(io::ErrorKind::WouldBlock.into()));
        }
        drop(core);

        Ok(match result {
            Ok(()) => IoAttempt::Ready(()),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => IoAttempt::WouldBlock,
            Err(error) if error.raw_os_error() == Some(EINTR) => IoAttempt::NoReadiness,
            Err(error) => IoAttempt::Error(error),
        })
    }

    pub(super) async fn wait_for_progress(&self, mode: WaitMode) -> io::Result<()> {
        #[cfg(feature = "usdt-probes")]
        crate::runtime::trace::probes::wait__start!(|| match mode {
            WaitMode::Block => crate::runtime::trace::WAIT_BLOCK,
            WaitMode::NonBlock => crate::runtime::trace::WAIT_NONBLOCK,
        });
        let result = wait_batch(&self.core, mode).await;
        #[cfg(feature = "usdt-probes")]
        crate::runtime::trace::probes::wait__done!(|| if result.is_ok() {
            crate::runtime::trace::WAIT_COMPLETED
        } else {
            crate::runtime::trace::WAIT_ERROR
        });
        result
    }

    pub(super) fn dispatch_ready_bounded(&self, limit: usize) -> io::Result<LoopOutcome> {
        {
            let mut core = self.core.borrow_mut();
            if core.in_loop {
                return Err(io::Error::other("recursive event loop invocation"));
            }
            core.in_loop = true;
        }
        let result = self.dispatch_ready(limit);
        let mut core = self.core.borrow_mut();
        #[cfg(test)]
        if result
            .as_ref()
            .is_ok_and(|outcome| *outcome == LoopOutcome::Idle)
        {
            core.capture_idle_snapshot();
        }
        core.turn_now = None;
        core.in_loop = false;
        result
    }

    #[cfg(test)]
    pub(super) fn event_loop(&self, mode: WaitMode) -> io::Result<LoopOutcome> {
        {
            let mut core = self.core.borrow_mut();
            if core.in_loop {
                return Err(io::Error::other("recursive event loop invocation"));
            }
            core.in_loop = true;
        }
        let wait_result = self
            .runtime
            .as_ref()
            .expect("direct event loop has no test runtime")
            .block_on(self.wait_for_progress(mode));
        let result = wait_result.and_then(|()| self.dispatch_ready(usize::MAX));
        let mut core = self.core.borrow_mut();
        #[cfg(test)]
        if result
            .as_ref()
            .is_ok_and(|outcome| *outcome == LoopOutcome::Idle)
        {
            core.capture_idle_snapshot();
        }
        core.turn_now = None;
        core.in_loop = false;
        result
    }

    fn dispatch_ready(&self, limit: usize) -> io::Result<LoopOutcome> {
        let mut dispatched = false;
        let mut dispatches = 0;
        while dispatches < limit {
            let token = {
                let mut core = self.core.borrow_mut();
                let Some(token) = core.ready.pop_front() else {
                    break;
                };
                token
            };
            let dispatch = match self.prepare_dispatch(token) {
                Ok(Some(dispatch)) => dispatch,
                Ok(None) => continue,
                Err(error) => return Err(error),
            };
            dispatched = true;

            if dispatch.counted {
                dispatches += self.dispatch_counted(token, dispatch, limit - dispatches)?;
            } else {
                if let Some(callback) = dispatch.callback {
                    if let Some(errno) = dispatch.callback_errno {
                        unsafe { *__errno_location() = errno };
                    }
                    #[cfg(feature = "usdt-probes")]
                    crate::runtime::trace::probes::dispatch__start!(|| (
                        crate::runtime::trace::pack_token(token),
                        dispatch.fd,
                        dispatch.mask,
                    ));
                    unsafe { callback(dispatch.fd, dispatch.mask, dispatch.argument) };
                    #[cfg(feature = "usdt-probes")]
                    crate::runtime::trace::probes::dispatch__done!(|| {
                        crate::runtime::trace::pack_token(token)
                    });
                }
                self.finish_dispatch(token, dispatch);
                dispatches += 1;
            }
        }
        Ok(if dispatched {
            LoopOutcome::Dispatched
        } else {
            LoopOutcome::Idle
        })
    }

    fn prepare_dispatch(&self, token: EventToken) -> io::Result<Option<DispatchSnapshot>> {
        let (mask, calls, config, persistent, once, had_io_binding) = {
            let core = self.core.borrow();
            let Some(event) = core.events.get(token) else {
                return Ok(None);
            };
            if event.queued_mask == 0 {
                return Ok(None);
            }
            (
                event.queued_mask,
                event.queued_calls,
                event.config,
                event.persistent(),
                event.once,
                event.config.events & IO_EVENTS != 0
                    && core
                        .registrations
                        .get(&event.config.fd)
                        .is_some_and(|registration| {
                            registration
                                .bindings
                                .iter()
                                .any(|binding| binding.token() == token)
                        }),
            )
        };
        let mut callback_errno = None;
        let persistent_rearm = if persistent && config.events & EV_SIGNAL == 0 {
            match self.prepare_persistent_timer_rearm(token, mask) {
                Ok(prepared) => prepared,
                // Fixed libevent deliberately delivers this activation even when its
                // internal persistent rearm fails; only the uncommitted rearm is lost.
                Err(error) => {
                    callback_errno = error.raw_os_error();
                    None
                }
            }
        } else {
            None
        };

        let mut core = self.core.borrow_mut();

        {
            let event = core.event_mut(token)?;
            event.queued_mask = 0;
            event.queued_calls = 0;
            if event.config.events & EV_SIGNAL != 0 {
                event.inflight_mask = mask;
                event.inflight_calls = calls;
            }
        }

        if persistent && config.events & EV_SIGNAL == 0 {
            if let Some(prepared) = persistent_rearm {
                commit_persistent_timer_rearm(&mut core, token, prepared);
            }
        } else {
            if !persistent {
                let event = core.event_mut(token)?;
                event.io_pending = false;
                event.signal_pending = false;
                if let Some(timer) = event.timer.as_mut() {
                    timer.pending = false;
                }
            }
        }
        let held_fd = (had_io_binding && !core.event(token)?.io_pending)
            .then(|| core.hold_dispatch_io(config.fd, token))
            .is_some_and(|held| held)
            .then_some(config.fd);

        Ok(Some(DispatchSnapshot {
            fd: config.fd,
            mask,
            callback: config.callback,
            argument: config.argument,
            counted: config.events & EV_SIGNAL != 0,
            held_fd,
            once,
            callback_errno,
        }))
    }

    fn prepare_persistent_timer_rearm(
        &self,
        token: EventToken,
        result: c_short,
    ) -> io::Result<Option<PreparedPersistentTimerRearm>> {
        let (revision, deadline, fd, interests) = {
            let core = self.core.borrow();
            let now = core.turn_now.unwrap_or_else(Instant::now);
            let Some(event) = core.events.get(token) else {
                return Ok(None);
            };
            let Some(timer) = event.timer.as_ref() else {
                return Ok(None);
            };
            let Some(interval) = timer.interval else {
                return Ok(None);
            };
            if interval.is_zero() {
                return Ok(None);
            }
            let revision = event
                .revision
                .checked_add(1)
                .ok_or_else(revision_exhausted)?;
            let relative_to = if result & EV_TIMEOUT != 0 {
                timer.deadline
            } else {
                now
            };
            let mut deadline = relative_to.checked_add(interval).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "timer deadline overflow")
            })?;
            if deadline < now {
                deadline = now.checked_add(interval).ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "timer deadline overflow")
                })?;
            }
            (
                revision,
                deadline,
                event.config.fd,
                event.config.events & IO_EVENTS,
            )
        };
        let binding = (fd >= 0 && interests != 0)
            .then(|| self.prepare_fd_binding(fd, token, revision, interests))
            .transpose()?;

        Ok(Some(PreparedPersistentTimerRearm {
            revision,
            deadline,
            binding,
        }))
    }

    fn dispatch_counted(
        &self,
        token: EventToken,
        mut dispatch: DispatchSnapshot,
        limit: usize,
    ) -> io::Result<usize> {
        let mut dispatched = 0;
        while dispatched < limit {
            let snapshot = {
                let mut core = self.core.borrow_mut();
                let Some(event) = core.events.get_mut(token) else {
                    break;
                };
                if event.inflight_calls == 0 {
                    event.inflight_mask = 0;
                    break;
                }
                event.inflight_calls -= 1;
                let config = event.config;
                (
                    config.fd,
                    config.callback,
                    config.argument,
                    event.inflight_mask,
                )
            };
            dispatch.fd = snapshot.0;
            dispatch.callback = snapshot.1;
            dispatch.argument = snapshot.2;
            dispatch.mask = snapshot.3;
            if let Some(callback) = dispatch.callback {
                #[cfg(feature = "usdt-probes")]
                crate::runtime::trace::probes::dispatch__start!(|| (
                    crate::runtime::trace::pack_token(token),
                    dispatch.fd,
                    dispatch.mask,
                ));
                unsafe { callback(dispatch.fd, dispatch.mask, dispatch.argument) };
                #[cfg(feature = "usdt-probes")]
                crate::runtime::trace::probes::dispatch__done!(|| {
                    crate::runtime::trace::pack_token(token)
                });
            }
            dispatched += 1;
        }

        let mut core = self.core.borrow_mut();
        let Some(event) = core.events.get_mut(token) else {
            return Ok(dispatched);
        };
        if event.inflight_calls == 0 {
            event.inflight_mask = 0;
            drop(core);
            self.finish_dispatch(token, dispatch);
            return Ok(dispatched);
        }

        let already_queued = event.queued_mask != 0;
        event.queued_mask |= event.inflight_mask;
        event.queued_calls = event
            .queued_calls
            .checked_add(event.inflight_calls)
            .ok_or_else(delivery_count_overflow)?;
        event.inflight_mask = 0;
        event.inflight_calls = 0;
        if !already_queued {
            core.ready.push_back(token);
        }
        Ok(dispatched)
    }

    fn finish_dispatch(&self, token: EventToken, dispatch: DispatchSnapshot) {
        let mut core = self.core.borrow_mut();
        if let Some(fd) = dispatch.held_fd {
            core.release_dispatch_hold(fd, token);
        }
        if dispatch.once {
            core.force_release(token);
        }
    }

    #[cfg(any(test, soma_internal_resource_probe))]
    pub(super) fn live_counts(&self) -> (usize, usize, usize) {
        let core = self.core.borrow();
        (
            core.events.len(),
            core.registrations.len(),
            core.ready.len(),
        )
    }

    #[cfg(test)]
    fn registration_binding_count_for_test(&self, fd: RawFd) -> usize {
        self.core
            .borrow()
            .registrations
            .get(&fd)
            .map_or(0, |registration| registration.bindings.len())
    }

    #[cfg(test)]
    fn set_fd_source_immediate_for_test(&self, fd: RawFd, kind: ImmediateKind) {
        self.core
            .borrow_mut()
            .registrations
            .get_mut(&fd)
            .expect("test registration disappeared")
            .source = FdSource::Immediate {
            fd: RawFdRef(fd),
            kind,
        };
    }

    #[cfg(test)]
    fn queue_capacities_for_test(&self) -> (usize, usize, usize) {
        let core = self.core.borrow();
        (
            core.ready.capacity(),
            core.activations.capacity(),
            core.timers.capacity(),
        )
    }

    #[cfg(test)]
    pub(super) fn fail_next_capacity_for_test(&self) {
        self.core.borrow().fail_next_capacity.set(true);
    }

    #[cfg(test)]
    pub(super) fn fail_next_readiness_for_test(&self, errno: c_int) {
        self.next_readiness_error.set(Some(errno));
    }

    #[cfg(test)]
    fn exhaust_revision_for_test(&self, owner: &event) {
        self.core
            .borrow_mut()
            .events
            .get_mut(owner.token)
            .expect("test event disappeared")
            .revision = u64::MAX;
    }

    #[cfg(test)]
    fn set_before_yield_for_test(&self, callback: impl FnOnce() + 'static) {
        self.core.borrow_mut().before_yield = Some(Box::new(callback));
    }

    #[cfg(test)]
    pub(super) fn watch_idle_snapshot_for_test(&self, owner: &event) {
        let mut core = self.core.borrow_mut();
        core.idle_snapshot_token = Some(owner.token);
        core.last_idle_snapshot = None;
    }

    #[cfg(test)]
    pub(super) fn last_idle_snapshot_for_test(&self) -> Option<IdleSnapshot> {
        self.core.borrow().last_idle_snapshot
    }

    #[cfg(test)]
    fn role_signal_count_for_test(&self, signum: c_int) -> usize {
        self.core
            .borrow()
            .role_signals
            .as_ref()
            .and_then(|sources| sources.iter().find(|source| source.signum == signum))
            .map_or(0, |source| source.receiver.count_for_test())
    }

    #[cfg(test)]
    fn set_role_signal_count_for_test(&self, signum: c_int, count: usize) {
        self.core
            .borrow()
            .role_signals
            .as_ref()
            .and_then(|sources| sources.iter().find(|source| source.signum == signum))
            .expect("role signal receiver is not installed")
            .receiver
            .set_count_for_test(count);
    }

    #[cfg(test)]
    fn advance_for_test(&self, duration: Duration) {
        self.runtime
            .as_ref()
            .expect("time advance has no test runtime")
            .block_on(tokio::time::advance(duration));
    }

    #[cfg(test)]
    fn shutdown_for_test(&self) {
        self.shutdown();
    }
}

impl Drop for EventHost {
    fn drop(&mut self) {
        self.core.borrow_mut().shutdown();
    }
}

struct DispatchSnapshot {
    fd: c_int,
    mask: c_short,
    callback: EventCallback,
    argument: *mut c_void,
    counted: bool,
    held_fd: Option<RawFd>,
    once: bool,
    callback_errno: Option<c_int>,
}

fn make_timer(base: Instant, delay: Duration, persistent: bool) -> io::Result<TimerState> {
    let deadline = base
        .checked_add(delay)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "timer deadline overflow"))?;
    let sleep = Box::try_new(sleep_until(deadline)).map_err(|_| out_of_memory())?;
    Ok(TimerState {
        deadline,
        interval: persistent.then_some(delay),
        sleep: Box::into_pin(sleep),
        pending: true,
    })
}

fn commit_persistent_timer_rearm(
    core: &mut HostCore,
    token: EventToken,
    prepared: PreparedPersistentTimerRearm,
) {
    let rearm_io = prepared.binding.is_some();
    if let Some(binding) = prepared.binding {
        core.commit_fd_binding(binding);
    }
    let event = core
        .events
        .get_mut(token)
        .expect("prepared persistent event disappeared");
    let timer = event.timer.as_mut().expect("timer metadata disappeared");
    timer.deadline = prepared.deadline;
    timer.sleep.as_mut().reset(prepared.deadline);
    timer.pending = true;
    event.revision = prepared.revision;
    event.io_pending = rearm_io;
}

async fn wait_batch(core: &RefCell<HostCore>, mode: WaitMode) -> io::Result<()> {
    pre_poll_sources(core).await?;
    #[cfg(test)]
    if let Some(callback) = core.borrow_mut().before_yield.take() {
        callback();
    }
    tokio::task::yield_now().await;
    collect_sources_once(core).await?;

    if !core.borrow().ready.is_empty() || mode == WaitMode::NonBlock {
        return Ok(());
    }
    #[cfg(test)]
    if let Some(error) = core.borrow().signal_configuration_error() {
        return Err(error);
    }
    if !core.borrow().has_poll_sources() {
        return Ok(());
    }

    poll_fn(|cx| match scan_and_queue(core, cx) {
        Ok(true) => Poll::Ready(Ok(())),
        Ok(false) => Poll::Pending,
        Err(error) => Poll::Ready(Err(error)),
    })
    .await
}

async fn pre_poll_sources(core: &RefCell<HostCore>) -> io::Result<()> {
    poll_fn(|cx| {
        let core = core.borrow();
        for registration in core.registrations.values() {
            let FdSource::Pollable(io) = &registration.source else {
                continue;
            };
            if registration.watches(EV_READ) {
                retain_poll_result(io.poll_read_ready(cx))?;
            }
            if registration.watches(EV_WRITE) {
                retain_poll_result(io.poll_write_ready(cx))?;
            }
        }
        Poll::Ready(Ok(()))
    })
    .await
}

fn retain_poll_result<T: AsRawFd>(
    result: Poll<io::Result<tokio::io::unix::AsyncFdReadyGuard<'_, T>>>,
) -> io::Result<()> {
    if let Poll::Ready(result) = result {
        let mut guard = result?;
        guard.retain_ready();
    }
    Ok(())
}

async fn collect_sources_once(core: &RefCell<HostCore>) -> io::Result<()> {
    poll_fn(|cx| Poll::Ready(scan_and_queue(core, cx).map(|_| ()))).await
}

fn scan_and_queue(core: &RefCell<HostCore>, cx: &mut Context<'_>) -> io::Result<bool> {
    let mut core = core.borrow_mut();
    core.turn_now = Some(Instant::now());

    core.activations.clear();
    {
        let HostCore {
            registrations,
            activations,
            ..
        } = &mut *core;
        for registration in registrations.values() {
            let mut ready = match &registration.source {
                FdSource::Immediate { .. } => {
                    let mut interests = 0;
                    if registration.watches(EV_READ) {
                        interests |= EV_READ;
                    }
                    if registration.watches(EV_WRITE) {
                        interests |= EV_WRITE;
                    }
                    interests
                }
                FdSource::Pollable(io) => {
                    let mut ready = 0;
                    if registration.watches(EV_READ) {
                        match io.poll_read_ready(cx) {
                            Poll::Ready(Ok(mut guard)) => {
                                guard.retain_ready();
                                ready |= EV_READ;
                            }
                            Poll::Ready(Err(error)) => return Err(error),
                            Poll::Pending => {}
                        }
                    }
                    if registration.watches(EV_WRITE) {
                        match io.poll_write_ready(cx) {
                            Poll::Ready(Ok(mut guard)) => {
                                guard.retain_ready();
                                ready |= EV_WRITE;
                            }
                            Poll::Ready(Err(error)) => return Err(error),
                            Poll::Pending => {}
                        }
                    }
                    ready
                }
            };
            if ready == 0 {
                continue;
            }
            for binding in &registration.bindings {
                let FdBinding::Pending {
                    token,
                    revision,
                    interests,
                } = *binding
                else {
                    continue;
                };
                let mask = interests & ready;
                if mask != 0 {
                    activations.push((token, revision, mask, 1));
                }
            }
        }
    }

    for index in 0..core.activations.len() {
        let (token, revision, mask, calls) = core.activations[index];
        let current = core.events.get(token).is_some_and(|event| {
            event.revision == revision && mask & IO_EVENTS != 0 && event.io_pending
        });
        if current {
            debug_assert_eq!(calls, 1);
            core.queue_activation(token, mask, 1)?;
        }
    }

    #[cfg(test)]
    scan_role_signals(&mut core, cx)?;

    core.timers.clear();
    {
        let HostCore { events, timers, .. } = &mut *core;
        for token in events.tokens() {
            let event = events.get(token).expect("timer token disappeared");
            if let Some(timer) = event.timer.as_ref().filter(|timer| timer.pending) {
                timers.push((timer.deadline, token, event.revision));
            }
        }
    }
    core.timers.sort_unstable_by(|left, right| {
        left.0
            .cmp(&right.0)
            .then_with(|| left.1.slot.cmp(&right.1.slot))
    });
    let now = core.turn_now.expect("turn time was not cached");
    for index in 0..core.timers.len() {
        let (deadline, token, revision) = core.timers[index];
        let ready = core
            .events
            .get_mut(token)
            .and_then(|event| event.timer.as_mut())
            .filter(|timer| timer.pending)
            .is_some_and(|timer| {
                deadline <= now || Future::poll(timer.sleep.as_mut(), cx).is_ready()
            });
        if ready {
            core.expire_timer(token, revision)?;
        }
    }
    Ok(!core.ready.is_empty())
}

#[cfg(test)]
fn scan_role_signals(core: &mut HostCore, cx: &mut Context<'_>) -> io::Result<()> {
    let Some(sources) = core.role_signals.as_mut() else {
        return Ok(());
    };

    let mut batches = [0_usize; ROLE_SIGNALS.len()];
    let mut overflowed = false;
    for (index, source) in sources.iter_mut().enumerate() {
        let wake_ready = source.receiver.poll_ready(cx).is_ready();
        let delivered = source.receiver.take_deliveries();
        overflowed |= delivered.overflowed;
        batches[index] = if source.signum == SIGCHLD {
            usize::from(wake_ready)
        } else {
            delivered.count
        };
    }
    if overflowed {
        return Err(delivery_count_overflow());
    }

    core.activations.clear();
    {
        let HostCore {
            events,
            activations,
            role_signals: Some(sources),
            ..
        } = core
        else {
            unreachable!("installed role signal sources disappeared")
        };
        for (source, calls) in sources.iter().zip(batches) {
            if calls == 0 {
                continue;
            }
            for token in events.tokens() {
                let event = events.get(token).expect("signal token disappeared");
                if event.config.fd == source.signum
                    && event.config.events & EV_SIGNAL != 0
                    && event.signal_pending
                {
                    activations.push((token, event.revision, EV_SIGNAL, calls));
                }
            }
        }
    }

    for index in 0..core.activations.len() {
        let (token, revision, _, calls) = core.activations[index];
        core.queue_counted_delivery(token, revision, calls)?;
    }
    Ok(())
}

fn out_of_memory() -> io::Error {
    io::Error::from_raw_os_error(ENOMEM)
}

fn revision_exhausted() -> io::Error {
    io::Error::other("event rearm revision exhausted")
}

fn registration_id_exhausted() -> io::Error {
    io::Error::other("FD registration generation exhausted")
}

fn delivery_count_overflow() -> io::Error {
    io::Error::from_raw_os_error(EOVERFLOW)
}

fn poll_io_ready(fd: RawFd, direction: IoDirection) -> io::Result<()> {
    let events = match direction {
        IoDirection::Read => POLLIN as c_short,
        IoDirection::Write => POLLOUT as c_short,
    };
    let mut status = pollfd {
        fd,
        events,
        revents: 0,
    };
    // SAFETY: status is live writable storage for one descriptor; timeout zero
    // never blocks or takes ownership of the borrowed descriptor.
    if unsafe { poll(&mut status, 1, 0) } < 0 {
        return Err(io::Error::last_os_error());
    }
    if status.revents & POLLNVAL as c_short != 0 {
        return Err(io::Error::from_raw_os_error(EBADF));
    }
    if status.revents == 0 {
        return Err(io::ErrorKind::WouldBlock.into());
    }
    Ok(())
}

#[cfg(test)]
#[path = "reactor_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "reactor_fd_tests.rs"]
mod fd_tests;

#[cfg(test)]
#[path = "reactor_signal_tests.rs"]
mod signal_tests;
