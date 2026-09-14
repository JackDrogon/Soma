/*
 * Copyright (c) 2000-2007 Niels Provos <provos@citi.umich.edu>
 * Copyright (c) 2007-2012 Niels Provos and Nick Mathewson
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 * 3. The name of the author may not be used to endorse or promote products
 *    derived from this software without specific prior written permission.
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

//! Isolated Tokio event host. Production continues to use `runtime::legacy`.

use std::cell::RefCell;
#[cfg(test)]
use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::future::{Future, poll_fn};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use core::ffi::{c_int, c_short, c_void};

use tokio::io::unix::AsyncFd;
use tokio::io::Interest;
use tokio::runtime::Runtime;
use tokio::time::{Instant, Sleep, sleep_until};

use crate::libc_bindings::{__errno_location, ENOMEM, iovec, readv, write};
use crate::runtime::{EventCallback, EventToken, build_current_thread, event};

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
pub(super) enum IoDirection {
    Read,
    Write,
}

/// A borrowed descriptor identity. Dropping it never closes the descriptor.
///
/// The caller must keep the same nonblocking descriptor open from a successful
/// `arm` until `before_fd_change` returns, and must call that gateway before
/// close, dup-overwrite, or ownership transfer.
#[derive(Debug)]
pub(super) struct RawFdRef(RawFd);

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
    io_pending: bool,
    signal_pending: bool,
    timer: Option<TimerState>,
    queued_mask: c_short,
    queued_calls: c_short,
    inflight_mask: c_short,
    inflight_calls: c_short,
    once: bool,
}

impl EventState {
    fn new(config: EventConfig, once: bool) -> Self {
        Self {
            config,
            revision: 1,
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
    QueuedHold(EventToken),
    DispatchHold(EventToken),
}

impl FdBinding {
    fn token(&self) -> EventToken {
        match *self {
            Self::Pending { token, .. } | Self::QueuedHold(token) | Self::DispatchHold(token) => {
                token
            }
        }
    }
}

struct FdRegistration {
    io: AsyncFd<RawFdRef>,
    bindings: Vec<FdBinding>,
}

struct PreparedFdBinding {
    fd: RawFd,
    token: EventToken,
    revision: u64,
    interests: c_short,
    registration: Option<FdRegistration>,
}

struct PreparedPersistentTimerRearm {
    revision: u64,
    deadline: Instant,
    binding: Option<PreparedFdBinding>,
}

impl FdRegistration {
    fn new(io: AsyncFd<RawFdRef>, bindings: Vec<FdBinding>) -> Self {
        Self { io, bindings }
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
}

#[derive(Default)]
struct HostCore {
    events: TokenSlots<EventState>,
    registrations: HashMap<RawFd, FdRegistration>,
    ready: VecDeque<EventToken>,
    activations: Vec<(EventToken, u64, c_short)>,
    timers: Vec<(Instant, EventToken, u64)>,
    in_loop: bool,
    turn_now: Option<Instant>,
    #[cfg(test)]
    fail_next_capacity: Cell<bool>,
    #[cfg(test)]
    before_yield: Option<Box<dyn FnOnce()>>,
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
            calls.max(0)
        } else {
            1
        };
        self.ready.push_back(token);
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
        if event.revision != revision
            || !event.timer.as_ref().is_some_and(|timer| timer.pending)
        {
            return Ok(());
        }
        let fd = event.config.fd;
        let had_io = event.io_pending;
        event.io_pending = false;
        event.signal_pending = false;
        event.timer.as_mut().expect("pending timer disappeared").pending = false;
        event.inflight_mask = 0;
        event.inflight_calls = 0;
        self.cancel_queued(token);
        if had_io {
            self.hold_queued_io(fd, token);
        }
        self.queue_activation(token, EV_TIMEOUT, 1)
    }

    fn remove_bindings(&mut self, fd: RawFd, token: EventToken) {
        let Some(registration) = self.registrations.get_mut(&fd) else {
            return;
        };
        registration.bindings.retain(|binding| binding.token() != token);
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
        let Some(registration) = self.registrations.get_mut(&fd) else {
            return;
        };
        registration.bindings.retain(|binding| {
            !matches!(binding, FdBinding::DispatchHold(held) if *held == token)
        });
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
        event.io_pending = false;
        event.signal_pending = false;
        if let Some(timer) = event.timer.as_mut() {
            timer.pending = false;
        }
        event.inflight_mask = 0;
        event.inflight_calls = 0;
        self.cancel_queued(token);
        if has_io_config {
            self.remove_bindings(fd, token);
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
        !self.registrations.is_empty()
            || self
                .events
                .tokens()
                .any(|token| {
                    self.events.get(token).is_some_and(|event| {
                        event.timer.as_ref().is_some_and(|timer| timer.pending)
                    })
                })
    }

    fn has_unwakeable_signal(&self) -> bool {
        self.events.tokens().any(|token| {
            self.events
                .get(token)
                .is_some_and(|event| event.signal_pending)
        })
    }

    fn shutdown(&mut self) {
        self.registrations.clear();
        self.ready.clear();
        self.activations.clear();
        self.timers.clear();
        while self.events.take_next().is_some() {}
    }
}

/// Isolated, synchronous-dispatch host for WP4 component tests.
///
/// It owns one current-thread runtime outside all C-allocated PODs. It does not
/// install OS signal watchers; `EV_SIGNAL` is supported only as counted manual
/// activation state until WP7.
pub(super) struct EventHost {
    core: RefCell<HostCore>,
    runtime: Runtime,
}

impl EventHost {
    pub(super) fn new() -> io::Result<Self> {
        Ok(Self {
            core: RefCell::new(HostCore::default()),
            runtime: build_current_thread()?,
        })
    }

    #[cfg(test)]
    fn new_paused_for_test() -> io::Result<Self> {
        use tokio::runtime::Builder;

        let runtime = Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .start_paused(true)
            .build()?;
        Ok(Self {
            core: RefCell::new(HostCore::default()),
            runtime,
        })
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
            let _entered = self.runtime.enter();
            Some(FdRegistration::new(
                AsyncFd::new(RawFdRef(fd))?,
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
                event.revision.checked_add(1).ok_or_else(revision_exhausted)?,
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

        let base_now = cached_now.unwrap_or_else(|| {
            let _entered = self.runtime.enter();
            Instant::now()
        });

        if timeout.is_some() {
            self.core.borrow().fail_capacity_if_requested()?;
        }
        let prepared_timer = {
            let _entered = self.runtime.enter();
            timeout
                .map(|delay| make_timer(base_now, delay, persistent))
                .transpose()?
        };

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

    /// Runs one real syscall against the registered descriptor and direction.
    ///
    /// The operation must use the supplied `RawFdRef` for that direction. In
    /// particular, it must not fabricate `WouldBlock`: Tokio clears cached
    /// readiness only when the actual syscall returns that error.
    pub(super) fn try_io<R>(
        &self,
        owner: &event,
        direction: IoDirection,
        operation: impl FnOnce(&RawFdRef) -> io::Result<R>,
    ) -> io::Result<R> {
        let core = self.core.borrow();
        let fd = core.event(owner.token)?.config.fd;
        let registration = core.registrations.get(&fd).ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotConnected, "event FD is not registered")
        })?;
        if !registration
            .bindings
            .iter()
            .any(|binding| binding.token() == owner.token)
        {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "event FD binding is not registered",
            ));
        }
        registration.io.try_io(
            match direction {
                IoDirection::Read => Interest::READABLE,
                IoDirection::Write => Interest::WRITABLE,
            },
            operation,
        )
    }

    pub(super) fn event_loop(&self, mode: WaitMode) -> io::Result<LoopOutcome> {
        {
            let mut core = self.core.borrow_mut();
            if core.in_loop {
                return Err(io::Error::other("recursive event loop invocation"));
            }
            core.in_loop = true;
        }

        let wait_result = self.runtime.block_on(wait_batch(&self.core, mode));
        let result = match wait_result {
            Ok(()) => self.dispatch_ready(),
            Err(error) => Err(error),
        };
        let mut core = self.core.borrow_mut();
        core.turn_now = None;
        core.in_loop = false;
        result
    }

    fn dispatch_ready(&self) -> io::Result<LoopOutcome> {
        let mut dispatched = false;
        loop {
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
                self.dispatch_counted(token, dispatch)?;
            } else {
                if let Some(callback) = dispatch.callback {
                    if let Some(errno) = dispatch.callback_errno {
                        unsafe { *__errno_location() = errno };
                    }
                    unsafe { callback(dispatch.fd, dispatch.mask, dispatch.argument) };
                }
                self.finish_dispatch(token, dispatch);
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
                    && core.registrations.get(&event.config.fd).is_some_and(
                        |registration| {
                            registration
                                .bindings
                                .iter()
                                .any(|binding| binding.token() == token)
                        },
                    ),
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
    ) -> io::Result<()> {
        loop {
            let snapshot = {
                let mut core = self.core.borrow_mut();
                let Some(event) = core.events.get_mut(token) else {
                    break;
                };
                if event.inflight_calls <= 0 {
                    event.inflight_mask = 0;
                    break;
                }
                event.inflight_calls -= 1;
                let config = event.config;
                (config.fd, config.callback, config.argument, event.inflight_mask)
            };
            dispatch.fd = snapshot.0;
            dispatch.callback = snapshot.1;
            dispatch.argument = snapshot.2;
            dispatch.mask = snapshot.3;
            if let Some(callback) = dispatch.callback {
                unsafe { callback(dispatch.fd, dispatch.mask, dispatch.argument) };
            }
        }
        self.finish_dispatch(token, dispatch);
        Ok(())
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

    #[cfg(test)]
    fn live_counts(&self) -> (usize, usize, usize) {
        let core = self.core.borrow();
        (core.events.len(), core.registrations.len(), core.ready.len())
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
    fn fail_next_capacity_for_test(&self) {
        self.core.borrow().fail_next_capacity.set(true);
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
    fn advance_for_test(&self, duration: Duration) {
        self.runtime.block_on(tokio::time::advance(duration));
    }

    #[cfg(test)]
    fn shutdown_for_test(&self) {
        self.core.borrow_mut().shutdown();
    }
}

impl Drop for EventHost {
    fn drop(&mut self) {
        self.core.get_mut().shutdown();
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
    let deadline = base.checked_add(delay).ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "timer deadline overflow")
    })?;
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
    if core.borrow().has_unwakeable_signal() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "OS signal subscriptions are deferred to WP7",
        ));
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
            if registration.watches(EV_READ) {
                retain_poll_result(registration.io.poll_read_ready(cx))?;
            }
            if registration.watches(EV_WRITE) {
                retain_poll_result(registration.io.poll_write_ready(cx))?;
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
            let mut ready = 0;
            if registration.watches(EV_READ) {
                match registration.io.poll_read_ready(cx) {
                    Poll::Ready(Ok(mut guard)) => {
                        guard.retain_ready();
                        ready |= EV_READ;
                    }
                    Poll::Ready(Err(error)) => return Err(error),
                    Poll::Pending => {}
                }
            }
            if registration.watches(EV_WRITE) {
                match registration.io.poll_write_ready(cx) {
                    Poll::Ready(Ok(mut guard)) => {
                        guard.retain_ready();
                        ready |= EV_WRITE;
                    }
                    Poll::Ready(Err(error)) => return Err(error),
                    Poll::Pending => {}
                }
            }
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
                    activations.push((token, revision, mask));
                }
            }
        }
    }

    for index in 0..core.activations.len() {
        let (token, revision, mask) = core.activations[index];
        let current = core.events.get(token).is_some_and(|event| {
            event.revision == revision && mask & IO_EVENTS != 0 && event.io_pending
        });
        if current {
            core.queue_activation(token, mask, 1)?;
        }
    }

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

fn out_of_memory() -> io::Error {
    io::Error::from_raw_os_error(ENOMEM)
}

fn revision_exhausted() -> io::Error {
    io::Error::other("event rearm revision exhausted")
}

#[cfg(test)]
#[path = "reactor_tests.rs"]
mod tests;
