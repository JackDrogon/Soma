/*
 * Copyright (c) 2002-2007 Niels Provos <provos@citi.umich.edu>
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

//! Tokio-owned event, buffer, and buffered-I/O facade objects.
//!
//! C callers retain only stable POD handles. The active backend and each
//! sidecar are cloned out of their registries before work starts, so no
//! registry borrow crosses a syscall or a business callback. A callback's
//! sidecar guard also keeps its bridge and handle alive if it frees itself.

use std::cell::{Cell, RefCell, UnsafeCell};
use std::io::{self, Read, Write};
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd, RawFd};
use std::rc::{Rc, Weak};
use std::time::Duration;

use core::ffi::{VaList, c_char, c_int, c_short, c_uchar, c_uint, c_void};

use crate::platform::libc_bindings::{
    __errno_location, EAGAIN, EINTR, EINVAL, ENOMEM, EOVERFLOW, iovec, readv, size_t, ssize_t,
    timeval, write as libc_write,
};

use super::buffer::Buffer;
use super::reactor::{
    EV_READ, EV_WRITE, EventHost, IoAttempt, IoDirection, LoopOutcome, RegistrationLease, WaitMode,
};
use super::signal::RoleSignalReceivers;
use super::slots::TokenSlots;
use super::{
    EventCallback, EventToken, bufferevent, bufferevent_data_cb, bufferevent_event_cb, evbuffer,
    evbuffer_eol_style, event,
};

type LogCallback = Option<unsafe extern "C" fn(c_int, *const c_char)>;

const MAX_SINGLE_IO: usize = 16 * 1024;
const BEV_EVENT_READING: c_short = 0x01;
const BEV_EVENT_WRITING: c_short = 0x02;
const BEV_EVENT_EOF: c_short = 0x10;
const BEV_EVENT_ERROR: c_short = 0x20;

#[derive(Clone, Copy, Eq, PartialEq)]
enum BufferDirection {
    Input,
    Output,
}

#[derive(Clone, Copy)]
struct ParentLink {
    bev_token: EventToken,
    direction: BufferDirection,
}

struct BufferSidecar {
    handle: Box<UnsafeCell<evbuffer>>,
    bytes: RefCell<Buffer>,
    parent: Cell<Option<ParentLink>>,
}

impl BufferSidecar {
    fn pointer(&self) -> *mut evbuffer {
        self.handle.get()
    }
}

struct BufferEventBridge {
    token: EventToken,
    read_event: Cell<event>,
    write_event: Cell<event>,
}

impl BufferEventBridge {
    fn owner(&self, direction: BufferDirection) -> event {
        match direction {
            BufferDirection::Input => self.read_event.get(),
            BufferDirection::Output => self.write_event.get(),
        }
    }

    fn set_owner(&self, direction: BufferDirection, owner: event) {
        match direction {
            BufferDirection::Input => self.read_event.set(owner),
            BufferDirection::Output => self.write_event.set(owner),
        }
    }
}

#[derive(Default)]
struct Watermark {
    low: usize,
    high: usize,
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum EmptyWriteEligibility {
    #[default]
    None,
    BatchTail,
    AwaitingReadiness,
}

struct BufferedIoState {
    enabled: c_short,
    armed: c_short,
    empty_write_eligibility: EmptyWriteEligibility,
    read: Watermark,
    write: Watermark,
    read_terminal: Option<(c_short, Option<io::Error>)>,
    #[cfg(test)]
    read_attempt_trace: ReadAttemptTrace,
}

#[cfg(test)]
const READ_ATTEMPT_TRACE_CAPACITY: usize = 8;

#[cfg(test)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ReadAttemptSnapshot {
    NoReadiness,
    WouldBlock,
    Ready(usize),
    Error(io::ErrorKind, Option<c_int>),
    ContractError(io::ErrorKind, Option<c_int>),
    Unused,
}

#[cfg(test)]
#[derive(Debug)]
struct ReadAttemptTrace {
    entries: [ReadAttemptSnapshot; READ_ATTEMPT_TRACE_CAPACITY],
    len: usize,
    truncated: bool,
}

#[cfg(test)]
impl Default for ReadAttemptTrace {
    fn default() -> Self {
        Self {
            entries: [ReadAttemptSnapshot::Unused; READ_ATTEMPT_TRACE_CAPACITY],
            len: 0,
            truncated: false,
        }
    }
}

#[cfg(test)]
impl ReadAttemptTrace {
    fn reset(&mut self) {
        self.len = 0;
        self.truncated = false;
    }

    fn push(&mut self, attempt: ReadAttemptSnapshot) {
        if self.len == self.entries.len() {
            self.truncated = true;
            return;
        }
        self.entries[self.len] = attempt;
        self.len += 1;
    }

    fn entries(&self) -> &[ReadAttemptSnapshot] {
        &self.entries[..self.len]
    }
}

impl Default for BufferedIoState {
    fn default() -> Self {
        Self {
            enabled: EV_WRITE,
            armed: 0,
            empty_write_eligibility: EmptyWriteEligibility::None,
            read: Watermark::default(),
            write: Watermark::default(),
            read_terminal: None,
            #[cfg(test)]
            read_attempt_trace: ReadAttemptTrace::default(),
        }
    }
}

struct BufferedIoSidecar {
    handle: Box<UnsafeCell<bufferevent>>,
    bridge: Box<BufferEventBridge>,
    input: Rc<BufferSidecar>,
    output: Rc<BufferSidecar>,
    state: RefCell<BufferedIoState>,
    lease: RefCell<Option<RegistrationLease>>,
    read_callback: bufferevent_data_cb,
    write_callback: bufferevent_data_cb,
    event_callback: bufferevent_event_cb,
    argument: *mut c_void,
}

impl BufferedIoSidecar {
    fn pointer(&self) -> *mut bufferevent {
        self.handle.get()
    }

    fn buffer(&self, direction: BufferDirection) -> &Rc<BufferSidecar> {
        match direction {
            BufferDirection::Input => &self.input,
            BufferDirection::Output => &self.output,
        }
    }
}

enum Object {
    Reserved,
    Buffer(Rc<BufferSidecar>),
    BufferedIo(Rc<BufferedIoSidecar>),
}

#[cfg(test)]
#[derive(Clone, Copy, Eq, PartialEq)]
enum AllocationStage {
    BufferHandle,
    BufferSidecar,
    BufferedIoHandle,
    BufferedIoBridge,
    BufferedIoInput,
    BufferedIoOutput,
    BufferedIoSidecar,
}

struct Backend {
    host: EventHost,
    objects: RefCell<TokenSlots<Object>>,
    #[cfg(test)]
    fail_allocation: Cell<Option<AllocationStage>>,
}

thread_local! {
    static ACTIVE: RefCell<Option<Rc<Backend>>> = const { RefCell::new(None) };
    static LOG_CALLBACK: Cell<LogCallback> = const { Cell::new(None) };
    static LAST_APPEND_BUFFER: RefCell<Option<(EventToken, Weak<BufferSidecar>)>> =
        const { RefCell::new(None) };
}

impl Backend {
    fn new() -> io::Result<Rc<Self>> {
        Self::with_host(EventHost::new_for_role()?)
    }

    #[cfg(test)]
    fn new_for_direct_test() -> io::Result<Rc<Self>> {
        Self::with_host(EventHost::new()?)
    }

    fn with_host(host: EventHost) -> io::Result<Rc<Self>> {
        Rc::try_new(Self {
            host,
            objects: RefCell::new(TokenSlots::default()),
            #[cfg(test)]
            fail_allocation: Cell::new(None),
        })
        .map_err(|_| out_of_memory())
    }

    fn reserve_object(&self) -> io::Result<EventToken> {
        self.objects
            .borrow_mut()
            .reserve_with(Object::Reserved, || Ok(()))
            .map_err(|()| out_of_memory())
    }

    fn new_buffer(&self) -> io::Result<Rc<BufferSidecar>> {
        let token = self.reserve_object()?;
        let allocated = (|| {
            self.check_allocation(AllocationStage::BufferHandle)?;
            let handle =
                Box::try_new(UnsafeCell::new(evbuffer { token })).map_err(|_| out_of_memory())?;
            self.check_allocation(AllocationStage::BufferSidecar)?;
            Rc::try_new(BufferSidecar {
                handle,
                bytes: RefCell::new(Buffer::new()),
                parent: Cell::new(None),
            })
            .map_err(|_| out_of_memory())
        })();

        match allocated {
            Ok(buffer) => {
                let installed = self
                    .objects
                    .borrow_mut()
                    .replace(token, Object::Buffer(Rc::clone(&buffer)));
                assert!(installed, "reserved buffer slot disappeared");
                Ok(buffer)
            }
            Err(error) => {
                drop(self.objects.borrow_mut().take(token));
                Err(error)
            }
        }
    }

    fn new_buffered_io(
        &self,
        fd: RawFd,
        read_callback: bufferevent_data_cb,
        write_callback: bufferevent_data_cb,
        event_callback: bufferevent_event_cb,
        argument: *mut c_void,
    ) -> io::Result<Rc<BufferedIoSidecar>> {
        let token = self.reserve_object()?;
        let constructed = self.construct_buffered_io(
            token,
            fd,
            read_callback,
            write_callback,
            event_callback,
            argument,
        );
        let sidecar = match constructed {
            Ok(sidecar) => sidecar,
            Err(error) => {
                drop(self.objects.borrow_mut().take(token));
                return Err(error);
            }
        };

        let installed = self
            .objects
            .borrow_mut()
            .replace(token, Object::BufferedIo(Rc::clone(&sidecar)));
        assert!(installed, "reserved buffered-I/O slot disappeared");
        sidecar.input.parent.set(Some(ParentLink {
            bev_token: token,
            direction: BufferDirection::Input,
        }));
        sidecar.output.parent.set(Some(ParentLink {
            bev_token: token,
            direction: BufferDirection::Output,
        }));
        Ok(sidecar)
    }

    fn construct_buffered_io(
        &self,
        token: EventToken,
        fd: RawFd,
        read_callback: bufferevent_data_cb,
        write_callback: bufferevent_data_cb,
        event_callback: bufferevent_event_cb,
        argument: *mut c_void,
    ) -> io::Result<Rc<BufferedIoSidecar>> {
        self.check_allocation(AllocationStage::BufferedIoInput)?;
        let input = self.new_buffer()?;
        self.check_allocation(AllocationStage::BufferedIoOutput)
            .inspect_err(|_| self.remove_buffer(&input))?;
        let output = match self.new_buffer() {
            Ok(output) => output,
            Err(error) => {
                self.remove_buffer(&input);
                return Err(error);
            }
        };

        let allocated = (|| {
            self.check_allocation(AllocationStage::BufferedIoHandle)?;
            let handle = Box::try_new(UnsafeCell::new(bufferevent { token }))
                .map_err(|_| out_of_memory())?;
            self.check_allocation(AllocationStage::BufferedIoBridge)?;
            let bridge = Box::try_new(BufferEventBridge {
                token,
                read_event: Cell::new(event::ZERO),
                write_event: Cell::new(event::ZERO),
            })
            .map_err(|_| out_of_memory())?;
            self.check_allocation(AllocationStage::BufferedIoSidecar)?;
            Rc::try_new(BufferedIoSidecar {
                handle,
                bridge,
                input: Rc::clone(&input),
                output: Rc::clone(&output),
                state: RefCell::new(BufferedIoState::default()),
                lease: RefCell::new(None),
                read_callback,
                write_callback,
                event_callback,
                argument,
            })
            .map_err(|_| out_of_memory())
        })();
        let sidecar = match allocated {
            Ok(sidecar) => sidecar,
            Err(error) => {
                self.remove_buffer(&input);
                self.remove_buffer(&output);
                return Err(error);
            }
        };

        let bridge_pointer = (&*sidecar.bridge) as *const BufferEventBridge as *mut c_void;
        let mut read_owner = event::ZERO;
        if let Err(error) = unsafe {
            self.host.initialize(
                &mut read_owner,
                fd,
                EV_READ,
                Some(buffered_read_ready),
                bridge_pointer,
            )
        } {
            self.remove_buffer(&input);
            self.remove_buffer(&output);
            return Err(error);
        }
        sidecar.bridge.read_event.set(read_owner);

        let mut write_owner = event::ZERO;
        if let Err(error) = unsafe {
            self.host.initialize(
                &mut write_owner,
                fd,
                EV_WRITE,
                Some(buffered_write_ready),
                bridge_pointer,
            )
        } {
            self.release_owner(&sidecar, BufferDirection::Input);
            self.remove_buffer(&input);
            self.remove_buffer(&output);
            return Err(error);
        }
        sidecar.bridge.write_event.set(write_owner);

        if fd >= 0 {
            let lease = match self
                .host
                .retain_registration(fd, [read_owner.token, write_owner.token])
            {
                Ok(lease) => lease,
                Err(error) => {
                    self.release_owner(&sidecar, BufferDirection::Input);
                    self.release_owner(&sidecar, BufferDirection::Output);
                    self.remove_buffer(&input);
                    self.remove_buffer(&output);
                    return Err(error);
                }
            };
            *sidecar.lease.borrow_mut() = Some(lease);
        }
        Ok(sidecar)
    }

    fn remove_buffer(&self, buffer: &BufferSidecar) {
        let token = unsafe { (*buffer.pointer()).token };
        drop(self.objects.borrow_mut().take(token));
    }

    fn buffer(&self, token: EventToken) -> Option<Rc<BufferSidecar>> {
        match self.objects.borrow().get(token) {
            Some(Object::Buffer(buffer)) => Some(Rc::clone(buffer)),
            _ => None,
        }
    }

    fn buffered_io(&self, token: EventToken) -> Option<Rc<BufferedIoSidecar>> {
        match self.objects.borrow().get(token) {
            Some(Object::BufferedIo(buffered_io)) => Some(Rc::clone(buffered_io)),
            _ => None,
        }
    }

    fn release_owner(&self, sidecar: &BufferedIoSidecar, direction: BufferDirection) {
        let mut owner = sidecar.bridge.owner(direction);
        if owner.token.is_valid() {
            self.host.release(&mut owner);
            sidecar.bridge.set_owner(direction, event::ZERO);
        }
    }

    fn free_buffered_io(&self, token: EventToken) {
        let removed = self.objects.borrow_mut().take(token);
        let Some(Object::BufferedIo(sidecar)) = removed.as_ref() else {
            return;
        };

        sidecar.input.parent.set(None);
        sidecar.output.parent.set(None);
        let input = self
            .objects
            .borrow_mut()
            .take(unsafe { (*sidecar.input.pointer()).token });
        let output = self
            .objects
            .borrow_mut()
            .take(unsafe { (*sidecar.output.pointer()).token });

        self.release_owner(sidecar, BufferDirection::Input);
        self.release_owner(sidecar, BufferDirection::Output);
        let lease = sidecar.lease.borrow_mut().take();
        drop(lease);
        drop(input);
        drop(output);
        drop(removed);
    }

    #[cfg(soma_internal_resource_probe)]
    fn resource_snapshot(&self) -> crate::runtime::probe::ResourceSnapshot {
        let objects = self.objects.borrow();
        let mut snapshot = crate::runtime::probe::ResourceSnapshot {
            backend: "tokio",
            tokio_objects: objects.len(),
            ..crate::runtime::probe::ResourceSnapshot::default()
        };
        for object in objects.values() {
            match object {
                Object::Reserved => snapshot.tokio_reserved += 1,
                Object::Buffer(_) => snapshot.tokio_buffers += 1,
                Object::BufferedIo(_) => snapshot.tokio_buffered_ios += 1,
            }
        }
        drop(objects);
        let (events, registrations, ready) = self.host.live_counts();
        snapshot.host_events = events;
        snapshot.host_registrations = registrations;
        snapshot.host_ready = ready;
        snapshot
    }

    #[cfg(not(test))]
    fn check_allocation(&self, _stage: AllocationStage) -> io::Result<()> {
        Ok(())
    }

    #[cfg(test)]
    fn check_allocation(&self, stage: AllocationStage) -> io::Result<()> {
        if self.fail_allocation.get() == Some(stage) {
            self.fail_allocation.set(None);
            Err(out_of_memory())
        } else {
            Ok(())
        }
    }

    #[cfg(test)]
    fn fail_next_allocation_for_test(&self, stage: AllocationStage) {
        self.fail_allocation.set(Some(stage));
    }
}

#[cfg(not(test))]
#[derive(Clone, Copy)]
enum AllocationStage {
    BufferHandle,
    BufferSidecar,
    BufferedIoHandle,
    BufferedIoBridge,
    BufferedIoInput,
    BufferedIoOutput,
    BufferedIoSidecar,
}

fn active() -> Option<Rc<Backend>> {
    ACTIVE.with(|active| active.borrow().as_ref().map(Rc::clone))
}

/// Finite wrapper around the existing resource wait and callback dispatch.
///
/// WP3a moves only the runtime driver. Every resource remains owned by the
/// existing backend until its later family-specific migration.
pub(crate) struct LegacyTail {
    backend: Rc<Backend>,
}

impl LegacyTail {
    pub(crate) fn active() -> io::Result<Self> {
        active()
            .map(|backend| Self { backend })
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "runtime is not active"))
    }

    pub(crate) async fn wait_for_progress(&self) -> io::Result<()> {
        self.backend.host.wait_for_progress(WaitMode::Block).await
    }

    pub(crate) async fn collect_progress(&self) -> io::Result<()> {
        self.backend
            .host
            .wait_for_progress(WaitMode::NonBlock)
            .await
    }

    pub(crate) fn dispatch_bounded(&self, limit: usize) -> io::Result<bool> {
        self.backend
            .host
            .dispatch_ready_bounded(limit)
            .map(|outcome| outcome == LoopOutcome::Dispatched)
    }

    pub(crate) fn has_pending_sources(&self) -> bool {
        self.backend.host.has_pending_sources()
    }
}

pub(crate) fn try_io_event<R>(
    owner: &event,
    direction: IoDirection,
    operation: impl FnOnce(&super::reactor::RawFdRef) -> io::Result<R>,
) -> io::Result<IoAttempt<R>> {
    let backend = active()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "runtime is not active"))?;
    backend.host.try_io(owner, direction, operation)
}

fn out_of_memory() -> io::Error {
    io::Error::from_raw_os_error(ENOMEM)
}

fn fail(errno: c_int) -> c_int {
    unsafe { *__errno_location() = errno };
    -1
}

fn null_error<T>(errno: c_int) -> *mut T {
    fail(errno);
    std::ptr::null_mut()
}

fn failed(error: io::Error) -> c_int {
    fail(error.raw_os_error().unwrap_or(EINVAL))
}

fn io_pending() -> c_int {
    fail(EAGAIN)
}

unsafe fn timeout_duration(timeout: *const timeval) -> io::Result<Option<Duration>> {
    if timeout.is_null() {
        return Ok(None);
    }
    let timeout = unsafe { &*timeout };
    let micros = i128::from(timeout.tv_sec) * 1_000_000 + i128::from(timeout.tv_usec);
    let micros =
        u64::try_from(micros.max(0)).map_err(|_| io::Error::from_raw_os_error(EOVERFLOW))?;
    Ok(Some(Duration::from_micros(micros)))
}

fn parent_buffered_io(
    backend: &Backend,
    buffer: &BufferSidecar,
) -> Option<(Rc<BufferedIoSidecar>, BufferDirection)> {
    let link = buffer.parent.get()?;
    backend
        .buffered_io(link.bev_token)
        .map(|sidecar| (sidecar, link.direction))
}

fn arm_direction(
    backend: &Backend,
    sidecar: &BufferedIoSidecar,
    direction: BufferDirection,
) -> io::Result<bool> {
    let bit = match direction {
        BufferDirection::Input => EV_READ,
        BufferDirection::Output => EV_WRITE,
    };
    let (terminal_pending, replace_empty_write_eligibility) = {
        let state = sidecar.state.borrow();
        if state.enabled & bit == 0 {
            return Ok(false);
        }
        let replace_empty_write_eligibility = direction == BufferDirection::Output
            && state.empty_write_eligibility != EmptyWriteEligibility::None;
        if state.armed & bit != 0 && !replace_empty_write_eligibility {
            return Ok(false);
        }
        if direction == BufferDirection::Input {
            let length = sidecar.input.bytes.borrow().len();
            if state.read.high != 0 && length >= state.read.high {
                return Ok(false);
            }
        }
        (
            direction == BufferDirection::Input && state.read_terminal.is_some(),
            replace_empty_write_eligibility,
        )
    };

    let owner = sidecar.bridge.owner(direction);
    if replace_empty_write_eligibility {
        backend.host.disarm(&owner)?;
        let mut state = sidecar.state.borrow_mut();
        state.armed &= !EV_WRITE;
        state.empty_write_eligibility = EmptyWriteEligibility::None;
    }
    if terminal_pending {
        // A zero timer crosses the application maintenance boundary, unlike activation.
        backend.host.arm(&owner, Some(Duration::ZERO))?;
    } else {
        backend.host.arm(&owner, None)?;
    }
    sidecar.state.borrow_mut().armed |= bit;
    Ok(true)
}

fn arm_empty_write_eligibility(backend: &Backend, sidecar: &BufferedIoSidecar) -> io::Result<bool> {
    {
        let state = sidecar.state.borrow();
        if state.enabled & EV_WRITE == 0 || sidecar.lease.borrow().is_none() {
            return Ok(false);
        }
        // Keep the pending batch-tail notification: repeated requests from a
        // hot pane must not cancel it before control mode can refill output.
        if state.empty_write_eligibility == EmptyWriteEligibility::BatchTail {
            return Ok(false);
        }
    }

    let owner = sidecar.bridge.owner(BufferDirection::Output);
    backend.host.arm_at_io_batch_tail(&owner)?;
    let mut state = sidecar.state.borrow_mut();
    state.armed |= EV_WRITE;
    state.empty_write_eligibility = EmptyWriteEligibility::BatchTail;
    Ok(true)
}

fn disarm_direction(
    backend: &Backend,
    sidecar: &BufferedIoSidecar,
    direction: BufferDirection,
) -> io::Result<()> {
    let bit = match direction {
        BufferDirection::Input => EV_READ,
        BufferDirection::Output => EV_WRITE,
    };
    if sidecar.state.borrow().armed & bit == 0 {
        return Ok(());
    }
    let owner = sidecar.bridge.owner(direction);
    backend.host.disarm(&owner)?;
    let mut state = sidecar.state.borrow_mut();
    state.armed &= !bit;
    if direction == BufferDirection::Output {
        state.empty_write_eligibility = EmptyWriteEligibility::None;
    }
    Ok(())
}

fn reserve_and_prepare_append(
    backend: &Backend,
    buffer: &BufferSidecar,
    length: usize,
) -> io::Result<()> {
    let required = if length == 0 && buffer.bytes.borrow().len() == 0 {
        1
    } else {
        length
    };
    buffer
        .bytes
        .borrow_mut()
        .try_reserve_append(required)
        .map_err(|_| out_of_memory())?;

    if length != 0 {
        if let Some((parent, BufferDirection::Output)) = parent_buffered_io(backend, buffer) {
            arm_direction(backend, &parent, BufferDirection::Output)?;
        }
    }
    Ok(())
}

fn append_bytes(backend: &Backend, buffer: &BufferSidecar, bytes: &[u8]) -> io::Result<()> {
    reserve_and_prepare_append(backend, buffer, bytes.len())?;
    buffer.bytes.borrow_mut().append_reserved(bytes);
    Ok(())
}

#[inline(always)]
fn append_buffer(token: EventToken) -> Option<Rc<BufferSidecar>> {
    LAST_APPEND_BUFFER.with(|last| {
        // Input parsing repeatedly appends to one standalone buffer. A Weak cache
        // avoids a registry walk per byte without extending the buffer lifetime.
        let cached = last.borrow().as_ref().and_then(|(cached_token, buffer)| {
            if *cached_token == token {
                buffer.upgrade()
            } else {
                None
            }
        });
        if let Some(buffer) = cached {
            return Some(buffer);
        }
        let buffer = active()?.buffer(token)?;
        *last.borrow_mut() = Some((token, Rc::downgrade(&buffer)));
        Some(buffer)
    })
}

fn notify_after_input_drain(backend: &Backend, buffer: &BufferSidecar) {
    let Some((parent, BufferDirection::Input)) = parent_buffered_io(backend, buffer) else {
        return;
    };
    drop(arm_direction(backend, &parent, BufferDirection::Input));
}

fn move_buffer(
    backend: &Backend,
    destination: &BufferSidecar,
    source: &BufferSidecar,
) -> io::Result<()> {
    if std::ptr::eq(destination, source) {
        return Ok(());
    }
    let source_length = source.bytes.borrow().len();
    if source_length == 0 {
        return Ok(());
    }

    destination
        .bytes
        .borrow_mut()
        .try_reserve_append(source_length)
        .map_err(|_| out_of_memory())?;
    if let Some((parent, BufferDirection::Output)) = parent_buffered_io(backend, destination) {
        arm_direction(backend, &parent, BufferDirection::Output)?;
    }

    destination
        .bytes
        .borrow_mut()
        .append_buffer(&mut source.bytes.borrow_mut())
        .map_err(|_| out_of_memory())?;
    notify_after_input_drain(backend, source);
    Ok(())
}

fn set_callback_errno(error: &io::Error) {
    if let Some(errno) = error.raw_os_error() {
        unsafe { *__errno_location() = errno };
    }
}

fn disable_after_io_failure(
    backend: &Backend,
    sidecar: Rc<BufferedIoSidecar>,
    direction: BufferDirection,
    condition: c_short,
    error: Option<&io::Error>,
) {
    let bit = match direction {
        BufferDirection::Input => EV_READ,
        BufferDirection::Output => EV_WRITE,
    };
    {
        let mut state = sidecar.state.borrow_mut();
        state.enabled &= !bit;
        state.armed &= !bit;
        if direction == BufferDirection::Output {
            state.empty_write_eligibility = EmptyWriteEligibility::None;
        }
    }
    let owner = sidecar.bridge.owner(direction);
    drop(backend.host.disarm(&owner));
    if let Some(error) = error {
        set_callback_errno(error);
    }

    let callback = sidecar.event_callback;
    let handle = sidecar.pointer();
    let argument = sidecar.argument;
    if let Some(callback) = callback {
        unsafe { callback(handle, condition, argument) };
    }
    // `sidecar` is intentionally the final live guard; do not access it after the callback.
}

fn invoke_data_callback(sidecar: Rc<BufferedIoSidecar>, direction: BufferDirection) {
    let callback = match direction {
        BufferDirection::Input => sidecar.read_callback,
        BufferDirection::Output => sidecar.write_callback,
    };
    let handle = sidecar.pointer();
    let argument = sidecar.argument;
    if let Some(callback) = callback {
        unsafe { callback(handle, argument) };
    }
    // `sidecar` is intentionally the final live guard; do not access it after the callback.
}

unsafe extern "C" fn buffered_read_ready(_: c_int, _: c_short, argument: *mut c_void) {
    let token = unsafe { (*argument.cast::<BufferEventBridge>()).token };
    let Some(backend) = active() else {
        return;
    };
    let Some(sidecar) = backend.buffered_io(token) else {
        return;
    };
    process_buffered_read(&backend, sidecar);
}

fn process_buffered_read(backend: &Backend, sidecar: Rc<BufferedIoSidecar>) {
    sidecar.state.borrow_mut().armed &= !EV_READ;
    #[cfg(test)]
    sidecar.state.borrow_mut().read_attempt_trace.reset();
    let (enabled, high) = {
        let state = sidecar.state.borrow();
        (state.enabled & EV_READ != 0, state.read.high)
    };
    if !enabled {
        return;
    }

    let pending_terminal = sidecar.state.borrow_mut().read_terminal.take();
    if let Some((condition, error)) = pending_terminal {
        disable_after_io_failure(
            backend,
            sidecar,
            BufferDirection::Input,
            condition,
            error.as_ref(),
        );
        return;
    }

    let current = sidecar.input.bytes.borrow().len();
    let limit = if high == 0 {
        MAX_SINGLE_IO
    } else {
        high.saturating_sub(current).min(MAX_SINGLE_IO)
    };
    if limit == 0 {
        return;
    }
    if sidecar
        .input
        .bytes
        .borrow_mut()
        .try_reserve_append(limit)
        .is_err()
    {
        let error = out_of_memory();
        disable_after_io_failure(
            backend,
            sidecar,
            BufferDirection::Input,
            BEV_EVENT_READING | BEV_EVENT_ERROR,
            Some(&error),
        );
        return;
    }

    let token = sidecar.bridge.token;
    let owner = sidecar.bridge.owner(BufferDirection::Input);
    let mut staging = MaybeUninit::<[u8; MAX_SINGLE_IO]>::uninit();
    let mut length = 0;
    let mut confirm_short_read = false;
    let mut terminal: Option<(c_short, Option<io::Error>)> = None;
    while length < limit {
        let requested = limit - length;
        let attempt = backend.host.try_io(&owner, IoDirection::Read, |fd| {
            let result = unsafe {
                // readv initializes only its returned byte count. No reference
                // to the uninitialized tail is formed, and only successful
                // contiguous reads contribute to the published prefix below.
                let vector = iovec {
                    iov_base: staging.as_mut_ptr().cast::<u8>().add(length).cast(),
                    iov_len: requested,
                };
                let read = readv(fd.as_raw_fd(), &vector, 1);
                if read < 0 {
                    Err(io::Error::last_os_error())
                } else {
                    Ok(read as usize)
                }
            };
            #[cfg(feature = "usdt-probes")]
            crate::runtime::trace::probes::buffer__read!(|| {
                let (result, errno) = crate::runtime::trace::io_result(&result);
                (
                    crate::runtime::trace::pack_token(owner.token),
                    fd.as_raw_fd(),
                    result,
                    errno,
                )
            });
            result
        });
        #[cfg(test)]
        {
            let snapshot = match &attempt {
                Err(error) => {
                    ReadAttemptSnapshot::ContractError(error.kind(), error.raw_os_error())
                }
                Ok(IoAttempt::NoReadiness) => ReadAttemptSnapshot::NoReadiness,
                Ok(IoAttempt::WouldBlock) => ReadAttemptSnapshot::WouldBlock,
                Ok(IoAttempt::Ready(read)) => ReadAttemptSnapshot::Ready(*read),
                Ok(IoAttempt::Error(error)) => {
                    ReadAttemptSnapshot::Error(error.kind(), error.raw_os_error())
                }
            };
            sidecar.state.borrow_mut().read_attempt_trace.push(snapshot);
        }
        match attempt {
            Err(error) => {
                terminal = Some((BEV_EVENT_READING | BEV_EVENT_ERROR, Some(error)));
                break;
            }
            Ok(IoAttempt::NoReadiness | IoAttempt::WouldBlock) => break,
            Ok(IoAttempt::Error(error)) if error.raw_os_error() == Some(EINTR) => break,
            Ok(IoAttempt::Error(error)) => {
                terminal = Some((BEV_EVENT_READING | BEV_EVENT_ERROR, Some(error)));
                break;
            }
            Ok(IoAttempt::Ready(0)) => {
                terminal = Some((BEV_EVENT_READING | BEV_EVENT_EOF, None));
                break;
            }
            Ok(IoAttempt::Ready(read)) => {
                length += read;
                if read < requested {
                    confirm_short_read = true;
                    break;
                }
            }
        }
    }
    if length != 0 {
        // SAFETY: each successful readv initialized the next contiguous part
        // of this prefix; EOF/errors never increase length, which is <= limit.
        let initialized =
            unsafe { std::slice::from_raw_parts(staging.as_ptr().cast::<u8>(), length) };
        sidecar
            .input
            .bytes
            .borrow_mut()
            .append_reserved(initialized);
    }
    let input_length = sidecar.input.bytes.borrow().len();
    let low = sidecar.state.borrow().read.low;

    // Let the data callback's queued work run before a following terminal condition.
    if length != 0 {
        sidecar.state.borrow_mut().read_terminal = terminal.take();
    }
    if terminal.is_none()
        && (high == 0 || input_length < high)
        && let Err(error) = arm_direction(backend, &sidecar, BufferDirection::Input)
    {
        terminal = Some((BEV_EVENT_READING | BEV_EVENT_ERROR, Some(error)));
    }
    if length != 0 && input_length >= low {
        invoke_data_callback(Rc::clone(&sidecar), BufferDirection::Input);
    }

    // Even poll(0) can wait for TTY work. Deliver the bytes before probing, then
    // recheck ownership because the callback may have disabled or freed us.
    let should_confirm = confirm_short_read
        && terminal.is_none()
        && backend.buffered_io(token).is_some_and(|current| {
            let state = current.state.borrow();
            Rc::ptr_eq(&current, &sidecar)
                && state.enabled & EV_READ != 0
                && state.armed & EV_READ != 0
                && state.read_terminal.is_none()
        });
    if should_confirm
        && let Err(error) | Ok(IoAttempt::Error(error)) =
            backend.host.confirm_io_ready(&owner, IoDirection::Read)
    {
        sidecar.state.borrow_mut().read_terminal =
            Some((BEV_EVENT_READING | BEV_EVENT_ERROR, Some(error)));
        // Replace the existing wait so this terminal condition crosses a turn.
        if let Err(error) = backend.host.arm(&owner, Some(Duration::ZERO)) {
            terminal = Some((BEV_EVENT_READING | BEV_EVENT_ERROR, Some(error)));
        }
    }

    if let Some((condition, error)) = terminal {
        let still_enabled = backend.buffered_io(token).is_some_and(|current| {
            Rc::ptr_eq(&current, &sidecar) && current.state.borrow().enabled & EV_READ != 0
        });
        if still_enabled {
            disable_after_io_failure(
                backend,
                sidecar,
                BufferDirection::Input,
                condition,
                error.as_ref(),
            );
        }
    }
}

unsafe extern "C" fn buffered_write_ready(_: c_int, _: c_short, argument: *mut c_void) {
    let token = unsafe { (*argument.cast::<BufferEventBridge>()).token };
    let Some(backend) = active() else {
        return;
    };
    let Some(sidecar) = backend.buffered_io(token) else {
        return;
    };
    process_buffered_write(&backend, sidecar);
}

fn process_buffered_write(backend: &Backend, sidecar: Rc<BufferedIoSidecar>) {
    let empty_write_eligibility = {
        let mut state = sidecar.state.borrow_mut();
        state.armed &= !EV_WRITE;
        std::mem::take(&mut state.empty_write_eligibility)
    };
    if sidecar.state.borrow().enabled & EV_WRITE == 0 {
        return;
    }

    let mut staging = [0_u8; MAX_SINGLE_IO];
    let staged = {
        let bytes = sidecar.output.bytes.borrow();
        let length = bytes.len().min(MAX_SINGLE_IO);
        staging[..length].copy_from_slice(&bytes.as_bytes()[..length]);
        length
    };
    let owner = sidecar.bridge.owner(BufferDirection::Output);
    if staged == 0 {
        if empty_write_eligibility == EmptyWriteEligibility::None {
            return;
        }
        let attempt = backend.host.confirm_io_ready(&owner, IoDirection::Write);
        match attempt {
            Err(error) | Ok(IoAttempt::Error(error)) => disable_after_io_failure(
                backend,
                sidecar,
                BufferDirection::Output,
                BEV_EVENT_WRITING | BEV_EVENT_ERROR,
                Some(&error),
            ),
            Ok(IoAttempt::NoReadiness | IoAttempt::WouldBlock) => {
                if let Err(error) = arm_direction(backend, &sidecar, BufferDirection::Output) {
                    disable_after_io_failure(
                        backend,
                        sidecar,
                        BufferDirection::Output,
                        BEV_EVENT_WRITING | BEV_EVENT_ERROR,
                        Some(&error),
                    );
                } else {
                    sidecar.state.borrow_mut().empty_write_eligibility =
                        EmptyWriteEligibility::AwaitingReadiness;
                }
            }
            Ok(IoAttempt::Ready(())) => {
                invoke_data_callback(sidecar, BufferDirection::Output);
            }
        }
        return;
    }

    let attempt = backend.host.try_io(&owner, IoDirection::Write, |fd| {
        let mut writer = fd;
        let result = writer.write(&staging[..staged]);
        #[cfg(feature = "usdt-probes")]
        crate::runtime::trace::probes::buffer__write!(|| {
            let (result, errno) = crate::runtime::trace::io_result(&result);
            (
                crate::runtime::trace::pack_token(owner.token),
                fd.as_raw_fd(),
                result,
                errno,
            )
        });
        result
    });
    let attempt = match attempt {
        Ok(attempt) => attempt,
        Err(error) => {
            disable_after_io_failure(
                backend,
                sidecar,
                BufferDirection::Output,
                BEV_EVENT_WRITING | BEV_EVENT_ERROR,
                Some(&error),
            );
            return;
        }
    };

    match attempt {
        IoAttempt::NoReadiness | IoAttempt::WouldBlock => {
            if let Err(error) = arm_direction(backend, &sidecar, BufferDirection::Output) {
                disable_after_io_failure(
                    backend,
                    sidecar,
                    BufferDirection::Output,
                    BEV_EVENT_WRITING | BEV_EVENT_ERROR,
                    Some(&error),
                );
            }
        }
        IoAttempt::Error(error) if error.raw_os_error() == Some(EINTR) => {
            if let Err(rearm_error) = arm_direction(backend, &sidecar, BufferDirection::Output) {
                disable_after_io_failure(
                    backend,
                    sidecar,
                    BufferDirection::Output,
                    BEV_EVENT_WRITING | BEV_EVENT_ERROR,
                    Some(&rearm_error),
                );
            }
        }
        IoAttempt::Error(error) => disable_after_io_failure(
            backend,
            sidecar,
            BufferDirection::Output,
            BEV_EVENT_WRITING | BEV_EVENT_ERROR,
            Some(&error),
        ),
        IoAttempt::Ready(0) => disable_after_io_failure(
            backend,
            sidecar,
            BufferDirection::Output,
            BEV_EVENT_WRITING | BEV_EVENT_EOF,
            None,
        ),
        IoAttempt::Ready(length) => {
            sidecar.output.bytes.borrow_mut().drain(length);
            let remaining = sidecar.output.bytes.borrow().len();
            let low = sidecar.state.borrow().write.low;
            if remaining == 0 {
                drop(disarm_direction(backend, &sidecar, BufferDirection::Output));
            } else if let Err(error) = arm_direction(backend, &sidecar, BufferDirection::Output) {
                disable_after_io_failure(
                    backend,
                    sidecar,
                    BufferDirection::Output,
                    BEV_EVENT_WRITING | BEV_EVENT_ERROR,
                    Some(&error),
                );
                return;
            }
            if remaining <= low {
                invoke_data_callback(sidecar, BufferDirection::Output);
            }
        }
    }
}

/// Called once after the last non-exec fork, with role signals still blocked.
pub(crate) fn start() -> io::Result<(LegacyTail, RoleSignalReceivers)> {
    if active().is_some() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "runtime already active",
        ));
    }
    let backend = Backend::new()?;
    let signals = RoleSignalReceivers::install()?;
    let legacy = LegacyTail {
        backend: Rc::clone(&backend),
    };
    ACTIVE.with(|active| *active.borrow_mut() = Some(backend));
    Ok((legacy, signals))
}

#[cfg(test)]
pub(crate) fn start_legacy_for_test() -> io::Result<()> {
    if active().is_some() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "runtime already active",
        ));
    }
    let backend = Backend::new_for_direct_test()?;
    ACTIVE.with(|active| *active.borrow_mut() = Some(backend));
    Ok(())
}

pub(crate) fn shutdown() {
    LAST_APPEND_BUFFER.with(|last| drop(last.borrow_mut().take()));
    let backend = ACTIVE.with(|active| active.borrow_mut().take());
    let Some(backend) = backend else {
        return;
    };
    #[cfg(soma_internal_resource_probe)]
    let before = backend.resource_snapshot();
    backend.host.shutdown();
    loop {
        let object = backend.objects.borrow_mut().take_next();
        let Some(object) = object else { break };
        drop(object);
    }
    #[cfg(soma_internal_resource_probe)]
    crate::runtime::probe::record_shutdown(before, backend.resource_snapshot());
}

#[cfg(soma_internal_resource_probe)]
pub(crate) fn resource_snapshot() -> crate::runtime::probe::ResourceSnapshot {
    active().map_or_else(
        || crate::runtime::probe::ResourceSnapshot {
            backend: "tokio-inactive",
            ..crate::runtime::probe::ResourceSnapshot::default()
        },
        |backend| backend.resource_snapshot(),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_event_set(
    owner: *mut event,
    fd: c_int,
    events: c_short,
    callback: EventCallback,
    argument: *mut c_void,
) {
    let Some(backend) = active() else {
        std::process::abort()
    };
    if let Err(error) = unsafe {
        backend
            .host
            .initialize(&mut *owner, fd, events, callback, argument)
    } {
        unsafe { (*owner).token = EventToken::INVALID };
        failed(error);
        std::process::abort();
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_event_add(owner: *mut event, timeout: *const timeval) -> c_int {
    let Some(backend) = active() else {
        return fail(EINVAL);
    };
    let result = unsafe { timeout_duration(timeout) }
        .and_then(|timeout| unsafe { backend.host.arm(&*owner, timeout) });
    result.map_or_else(failed, |()| 0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_event_del(owner: *mut event) -> c_int {
    let Some(backend) = active() else {
        return fail(EINVAL);
    };
    unsafe { backend.host.disarm(&*owner) }.map_or_else(failed, |()| 0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_event_release(owner: *mut event) {
    if let Some(backend) = active() {
        unsafe { backend.host.release(&mut *owner) };
    } else {
        unsafe { (*owner).token = EventToken::INVALID };
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_event_active(owner: *mut event, events: c_int, calls: c_short) {
    let Some(backend) = active() else { return };
    if !unsafe { backend.host.initialized(&*owner) } {
        return;
    }
    if let Err(error) = unsafe { backend.host.activate(&*owner, events as c_short, calls) } {
        failed(error);
        std::process::abort();
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_event_once(
    fd: c_int,
    events: c_short,
    callback: EventCallback,
    argument: *mut c_void,
    timeout: *const timeval,
) -> c_int {
    let Some(backend) = active() else {
        return fail(EINVAL);
    };
    let result = unsafe { timeout_duration(timeout) }.and_then(|timeout| unsafe {
        backend
            .host
            .schedule_once(fd, events, callback, argument, timeout)
    });
    result.map_or_else(failed, |_| 0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_event_initialized(owner: *const event) -> c_int {
    active().map_or(0, |backend| {
        i32::from(unsafe { backend.host.initialized(&*owner) })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_event_pending(
    owner: *const event,
    events: c_short,
    _timeout: *mut timeval,
) -> c_int {
    // Soma's pending queries request only the mask and always pass a null timeval.
    active().map_or(0, |backend| {
        i32::from(unsafe { backend.host.pending(&*owner, events) })
    })
}

#[cfg(test)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_event_loop(flags: c_int) -> c_int {
    let Some(backend) = active() else {
        return fail(EINVAL);
    };
    let mode = if flags & 2 != 0 {
        WaitMode::NonBlock
    } else {
        WaitMode::Block
    };
    loop {
        match backend.host.event_loop(mode) {
            Ok(LoopOutcome::Idle) if !backend.host.has_pending_sources() => return 1,
            Ok(LoopOutcome::Idle) if mode == WaitMode::NonBlock => return 0,
            Ok(LoopOutcome::Idle) => {}
            Ok(LoopOutcome::Dispatched) if flags & 3 != 0 => return 0,
            Ok(LoopOutcome::Dispatched) => {}
            Err(error) => {
                let callback = LOG_CALLBACK.with(Cell::get);
                if let Some(callback) = callback {
                    unsafe { callback(3, c"Tokio event loop failed".as_ptr()) };
                }
                return failed(error);
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_event_set_log_callback(callback: LogCallback) {
    LOG_CALLBACK.with(|stored| stored.set(callback));
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_evbuffer_new() -> *mut evbuffer {
    let Some(backend) = active() else {
        return null_error(EINVAL);
    };
    match backend.new_buffer() {
        Ok(buffer) => buffer.pointer(),
        Err(error) => null_error(error.raw_os_error().unwrap_or(ENOMEM)),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_evbuffer_free(buffer: *mut evbuffer) {
    if buffer.is_null() {
        return;
    }
    let token = unsafe { (*buffer).token };
    if let Some(backend) = active() {
        if let Some(buffer) = backend.buffer(token) {
            buffer.parent.set(None);
        }
        drop(backend.objects.borrow_mut().take(token));
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_evbuffer_add(
    buffer: *mut evbuffer,
    data: *const c_void,
    length: size_t,
) -> c_int {
    let token = unsafe { (*buffer).token };
    let bytes = if length == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(data.cast::<u8>(), length) }
    };
    let Some(buffer) = append_buffer(token) else {
        return fail(EINVAL);
    };
    if buffer.parent.get().is_none() {
        return buffer
            .bytes
            .borrow_mut()
            .append(bytes)
            .map_or_else(|_| fail(ENOMEM), |()| 0);
    }
    let Some(backend) = active() else {
        return fail(EINVAL);
    };
    append_bytes(&backend, &buffer, bytes).map_or_else(failed, |()| 0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_evbuffer_add_buffer(
    destination: *mut evbuffer,
    source: *mut evbuffer,
) -> c_int {
    let destination_token = unsafe { (*destination).token };
    let source_token = unsafe { (*source).token };
    if destination_token == source_token {
        return 0;
    }
    let Some(backend) = active() else {
        return fail(EINVAL);
    };
    let Some(destination) = backend.buffer(destination_token) else {
        return fail(EINVAL);
    };
    let Some(source) = backend.buffer(source_token) else {
        return fail(EINVAL);
    };
    move_buffer(&backend, &destination, &source).map_or_else(failed, |()| 0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_evbuffer_add_printf(
    buffer: *mut evbuffer,
    format: *const c_char,
    mut arguments: ...
) -> c_int {
    unsafe { soma_evbuffer_add_vprintf(buffer, format, arguments.clone()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_evbuffer_add_vprintf(
    buffer: *mut evbuffer,
    format: *const c_char,
    arguments: VaList,
) -> c_int {
    let token = unsafe { (*buffer).token };
    let Some(backend) = active() else {
        return fail(EINVAL);
    };
    let Some(destination) = backend.buffer(token) else {
        return fail(EINVAL);
    };

    let mut formatted = Buffer::new();
    let length = match unsafe { formatted.append_vprintf(format, arguments) } {
        Ok(length) => length,
        Err(_) => return fail(ENOMEM),
    };
    if length < 0 {
        return length;
    }
    if let Err(error) = reserve_and_prepare_append(&backend, &destination, length as usize) {
        return failed(error);
    }
    destination
        .bytes
        .borrow_mut()
        .append_buffer(&mut formatted)
        .map_or_else(|_| fail(ENOMEM), |()| length)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_evbuffer_get_length(buffer: *const evbuffer) -> size_t {
    let token = unsafe { (*buffer).token };
    active()
        .and_then(|backend| backend.buffer(token))
        .map_or(0, |buffer| buffer.bytes.borrow().len() as size_t)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_evbuffer_pullup(
    buffer: *mut evbuffer,
    length: ssize_t,
) -> *mut c_uchar {
    let token = unsafe { (*buffer).token };
    let Some(buffer) = active().and_then(|backend| backend.buffer(token)) else {
        return null_error(EINVAL);
    };
    // As with libevent, this view remains valid only until the buffer is mutated or freed.
    buffer
        .bytes
        .borrow_mut()
        .pullup_mut(length as isize)
        .map_or(std::ptr::null_mut(), |bytes| bytes.as_mut_ptr())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_evbuffer_drain(buffer: *mut evbuffer, length: size_t) -> c_int {
    let token = unsafe { (*buffer).token };
    let Some(backend) = active() else {
        return fail(EINVAL);
    };
    let Some(buffer) = backend.buffer(token) else {
        return fail(EINVAL);
    };
    buffer.bytes.borrow_mut().drain(length);
    notify_after_input_drain(&backend, &buffer);
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_evbuffer_readln(
    buffer: *mut evbuffer,
    length: *mut size_t,
    style: c_uint,
) -> *mut c_char {
    if !length.is_null() {
        unsafe { *length = 0 };
    }
    let token = unsafe { (*buffer).token };
    let Some(backend) = active() else {
        return null_error(EINVAL);
    };
    let Some(buffer) = backend.buffer(token) else {
        return null_error(EINVAL);
    };
    let line = buffer
        .bytes
        .borrow_mut()
        .read_line(evbuffer_eol_style(style));
    match line {
        Ok(Some(line)) => {
            notify_after_input_drain(&backend, &buffer);
            let (pointer, count) = line.into_raw();
            if !length.is_null() {
                unsafe { *length = count as size_t };
            }
            pointer
        }
        Ok(None) => std::ptr::null_mut(),
        Err(_) => null_error(ENOMEM),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_evbuffer_readline(buffer: *mut evbuffer) -> *mut c_char {
    unsafe {
        soma_evbuffer_readln(
            buffer,
            std::ptr::null_mut(),
            evbuffer_eol_style::EVBUFFER_EOL_ANY.0,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_evbuffer_read_event(
    buffer: *mut evbuffer,
    owner: *const event,
    _fd: c_int,
    amount: c_int,
) -> c_int {
    if amount == 0 {
        return 0;
    }
    let token = unsafe { (*buffer).token };
    let Some(backend) = active() else {
        return fail(EINVAL);
    };
    let Some(buffer) = backend.buffer(token) else {
        return fail(EINVAL);
    };
    let limit = if amount < 0 {
        MAX_SINGLE_IO
    } else {
        (amount as usize).min(MAX_SINGLE_IO)
    };
    if buffer.bytes.borrow_mut().try_reserve_append(limit).is_err() {
        return fail(ENOMEM);
    }

    let mut staging = [0_u8; MAX_SINGLE_IO];
    let result = unsafe {
        backend.host.try_io(&*owner, IoDirection::Read, |fd| {
            let mut reader = fd;
            reader.read(&mut staging[..limit])
        })
    };
    match result {
        Ok(IoAttempt::Ready(length)) => {
            buffer
                .bytes
                .borrow_mut()
                .append_reserved(&staging[..length]);
            length as c_int
        }
        Ok(IoAttempt::NoReadiness | IoAttempt::WouldBlock) => io_pending(),
        Ok(IoAttempt::Error(error)) | Err(error) => failed(error),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_evbuffer_read(
    buffer: *mut evbuffer,
    fd: c_int,
    amount: c_int,
) -> c_int {
    if amount == 0 {
        return 0;
    }
    let token = unsafe { (*buffer).token };
    let Some(backend) = active() else {
        return fail(EINVAL);
    };
    let Some(buffer) = backend.buffer(token) else {
        return fail(EINVAL);
    };
    let limit = if amount < 0 {
        MAX_SINGLE_IO
    } else {
        (amount as usize).min(MAX_SINGLE_IO)
    };
    if buffer.bytes.borrow_mut().try_reserve_append(limit).is_err() {
        return fail(ENOMEM);
    }

    let mut staging = [0_u8; MAX_SINGLE_IO];
    let vector = iovec {
        iov_base: staging.as_mut_ptr().cast(),
        iov_len: limit,
    };
    let length = unsafe { readv(fd, &raw const vector, 1) };
    if length < 0 {
        return -1;
    }
    let length = length as usize;
    buffer
        .bytes
        .borrow_mut()
        .append_reserved(&staging[..length]);
    length as c_int
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_evbuffer_write_event(
    buffer: *mut evbuffer,
    owner: *const event,
    _fd: c_int,
) -> c_int {
    let token = unsafe { (*buffer).token };
    let Some(backend) = active() else {
        return fail(EINVAL);
    };
    let Some(buffer) = backend.buffer(token) else {
        return fail(EINVAL);
    };
    let mut staging = [0_u8; MAX_SINGLE_IO];
    let staged = {
        let bytes = buffer.bytes.borrow();
        let length = bytes.len().min(MAX_SINGLE_IO);
        staging[..length].copy_from_slice(&bytes.as_bytes()[..length]);
        length
    };
    if staged == 0 {
        return 0;
    }

    let result = unsafe {
        backend.host.try_io(&*owner, IoDirection::Write, |fd| {
            let mut writer = fd;
            writer.write(&staging[..staged])
        })
    };
    match result {
        Ok(IoAttempt::Ready(length)) => {
            buffer.bytes.borrow_mut().drain(length);
            notify_after_input_drain(&backend, &buffer);
            length as c_int
        }
        Ok(IoAttempt::NoReadiness | IoAttempt::WouldBlock) => io_pending(),
        Ok(IoAttempt::Error(error)) | Err(error) => failed(error),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_evbuffer_write(buffer: *mut evbuffer, fd: c_int) -> c_int {
    let token = unsafe { (*buffer).token };
    let Some(backend) = active() else {
        return fail(EINVAL);
    };
    let Some(buffer) = backend.buffer(token) else {
        return fail(EINVAL);
    };
    let mut staging = [0_u8; MAX_SINGLE_IO];
    let staged = {
        let bytes = buffer.bytes.borrow();
        let length = bytes.len().min(MAX_SINGLE_IO);
        staging[..length].copy_from_slice(&bytes.as_bytes()[..length]);
        length
    };
    if staged == 0 {
        return 0;
    }

    let length = unsafe { libc_write(fd, staging.as_ptr().cast(), staged) };
    if length < 0 {
        return -1;
    }
    let length = length as usize;
    buffer.bytes.borrow_mut().drain(length);
    notify_after_input_drain(&backend, &buffer);
    length as c_int
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_bufferevent_new(
    fd: c_int,
    read_callback: bufferevent_data_cb,
    write_callback: bufferevent_data_cb,
    event_callback: bufferevent_event_cb,
    argument: *mut c_void,
) -> *mut bufferevent {
    let Some(backend) = active() else {
        return null_error(EINVAL);
    };
    match backend.new_buffered_io(fd, read_callback, write_callback, event_callback, argument) {
        Ok(sidecar) => sidecar.pointer(),
        Err(error) => null_error(error.raw_os_error().unwrap_or(ENOMEM)),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_bufferevent_free(buffered_io: *mut bufferevent) {
    if buffered_io.is_null() {
        return;
    }
    let token = unsafe { (*buffered_io).token };
    if let Some(backend) = active() {
        backend.free_buffered_io(token);
    }
}

fn buffered_io_child(
    backend: &Backend,
    buffered_io: *mut bufferevent,
    direction: BufferDirection,
) -> *mut evbuffer {
    let token = unsafe { (*buffered_io).token };
    backend
        .buffered_io(token)
        .map_or(std::ptr::null_mut(), |sidecar| {
            sidecar.buffer(direction).pointer()
        })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_bufferevent_get_input(
    buffered_io: *mut bufferevent,
) -> *mut evbuffer {
    active().map_or(std::ptr::null_mut(), |backend| {
        buffered_io_child(&backend, buffered_io, BufferDirection::Input)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_bufferevent_get_output(
    buffered_io: *mut bufferevent,
) -> *mut evbuffer {
    active().map_or(std::ptr::null_mut(), |backend| {
        buffered_io_child(&backend, buffered_io, BufferDirection::Output)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_bufferevent_write(
    buffered_io: *mut bufferevent,
    data: *const c_void,
    length: size_t,
) -> c_int {
    let output = unsafe { soma_bufferevent_get_output(buffered_io) };
    if output.is_null() {
        return fail(EINVAL);
    }
    unsafe { soma_evbuffer_add(output, data, length) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_bufferevent_write_buffer(
    buffered_io: *mut bufferevent,
    source: *mut evbuffer,
) -> c_int {
    let output = unsafe { soma_bufferevent_get_output(buffered_io) };
    if output.is_null() {
        return fail(EINVAL);
    }
    unsafe { soma_evbuffer_add_buffer(output, source) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_bufferevent_enable(
    buffered_io: *mut bufferevent,
    events: c_short,
) -> c_int {
    let token = unsafe { (*buffered_io).token };
    let Some(backend) = active() else {
        return fail(EINVAL);
    };
    let Some(sidecar) = backend.buffered_io(token) else {
        return fail(EINVAL);
    };
    sidecar.state.borrow_mut().enabled |= events & (EV_READ | EV_WRITE);

    if events & EV_READ != 0 {
        if let Err(error) = arm_direction(&backend, &sidecar, BufferDirection::Input) {
            return failed(error);
        }
    }
    if events & EV_WRITE != 0 {
        let output_empty = sidecar.output.bytes.borrow().len() == 0;
        let result = if output_empty {
            arm_empty_write_eligibility(&backend, &sidecar)
        } else {
            arm_direction(&backend, &sidecar, BufferDirection::Output)
        };
        if let Err(error) = result {
            return failed(error);
        }
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_bufferevent_disable(
    buffered_io: *mut bufferevent,
    events: c_short,
) -> c_int {
    let token = unsafe { (*buffered_io).token };
    let Some(backend) = active() else {
        return fail(EINVAL);
    };
    let Some(sidecar) = backend.buffered_io(token) else {
        return fail(EINVAL);
    };
    sidecar.state.borrow_mut().enabled &= !(events & (EV_READ | EV_WRITE));

    if events & EV_READ != 0 {
        if let Err(error) = disarm_direction(&backend, &sidecar, BufferDirection::Input) {
            return failed(error);
        }
    }
    if events & EV_WRITE != 0 {
        if let Err(error) = disarm_direction(&backend, &sidecar, BufferDirection::Output) {
            return failed(error);
        }
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_bufferevent_setwatermark(
    buffered_io: *mut bufferevent,
    events: c_short,
    low_mark: size_t,
    high_mark: size_t,
) {
    let token = unsafe { (*buffered_io).token };
    let Some(backend) = active() else { return };
    let Some(sidecar) = backend.buffered_io(token) else {
        return;
    };
    {
        let mut state = sidecar.state.borrow_mut();
        if events & EV_READ != 0 {
            state.read.low = low_mark;
            state.read.high = high_mark;
        }
        if events & EV_WRITE != 0 {
            state.write.low = low_mark;
            state.write.high = high_mark;
        }
    }

    if events & EV_READ != 0 {
        let input_length = sidecar.input.bytes.borrow().len();
        if high_mark != 0 && input_length >= high_mark {
            if let Err(error) = disarm_direction(&backend, &sidecar, BufferDirection::Input) {
                failed(error);
            }
        } else if let Err(error) = arm_direction(&backend, &sidecar, BufferDirection::Input) {
            failed(error);
        }
    }
}

#[cfg(test)]
#[path = "backend_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "backend_owner_tests.rs"]
mod owner_tests;
